//! The key bar at the bottom of the pane while hover select or hat mode is
//! on (`mode-key-display.ts`): each key and what it would do now, a line of
//! help, and the session's tally.

use eframe::egui::{self, pos2, vec2, Color32, FontFamily, Pos2, Rect, Sense, Stroke, StrokeKind, Vec2};

use crate::chrome::{self, css_job, Tokens};

#[derive(Clone, Copy, Default, PartialEq, Debug)]
pub enum CapState {
    #[default]
    Normal,
    Lit,
    Dim,
    Done,
}

/// How a format looks on its key and its name.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Ink {
    Underline,
    Emphasis,
    Highlight,
}

#[derive(Clone, Default, Debug)]
pub struct Cap {
    pub key: String,
    pub action: String,
    pub state: CapState,
    /// The name is shown the way the format looks.
    pub tone: Option<Ink>,
    /// The letter on the key is.
    pub glyph: Option<Ink>,
}

impl Cap {
    pub fn new(key: impl Into<String>, action: impl Into<String>) -> Cap {
        Cap { key: key.into(), action: action.into(), ..Default::default() }
    }

    pub fn state(mut self, s: CapState) -> Cap {
        self.state = s;
        self
    }
}

#[derive(Clone, Default, Debug)]
pub struct Model {
    pub title: &'static str,
    pub close: &'static str,
    pub note: &'static str,
    pub caps: Vec<Cap>,
    pub chip: &'static str,
    pub hint: String,
    pub highlight: Option<Color32>,
    /// Without the keys: only the name and the buttons.
    pub compact: bool,
    /// The tally's rows, when it is kept.
    pub tally: Option<Vec<[String; 3]>>,
}

#[derive(Default)]
pub struct Bar {
    size: Vec2,
    since: Option<f64>,
    flash: Option<(String, f64)>,
    refused: f64,
    nudged: f64,
    pressed: [f64; 6],
    tally: bool,
    /// Read out by a screen reader.
    pub spoken: String,
}

#[derive(Clone, Copy, PartialEq, Debug)]
pub enum Pressed {
    Close,
    Settings,
}

const GAP: f32 = 14.0;

fn alpha(c: Color32, a: f32) -> Color32 {
    c.gamma_multiply(a.clamp(0.0, 1.0))
}

impl Bar {
    /// Say `text` where the help line is, for a moment.
    pub fn flash(&mut self, text: impl Into<String>, now: f64) {
        let text = text.into();
        self.spoken = text.clone();
        self.flash = Some((text, now + 2.4));
    }

    /// Shake: that key did nothing.
    pub fn refuse(&mut self, now: f64) {
        self.refused = now;
    }

    /// The name jumps: typing is off.
    pub fn nudge(&mut self, now: f64) {
        self.nudged = now;
    }

    pub fn press(&mut self, i: usize, now: f64) {
        if let Some(p) = self.pressed.get_mut(i) {
            *p = now;
        }
    }

    pub fn hide(&mut self) {
        self.since = None;
        self.flash = None;
        self.size = Vec2::ZERO;
    }

    /// Draw it at the bottom of `pane`, over anything in `avoid`. Also gives
    /// the room the document needs under its text.
    pub fn show(&mut self, ctx: &egui::Context, id: egui::Id, pane: Rect, avoid: Option<Rect>, m: &Model, still: bool) -> (Option<Pressed>, f32) {
        let t = chrome::tokens(ctx);
        let now = ctx.input(|i| i.time);
        let since = *self.since.get_or_insert(now);
        let live = |at: f64, len: f64| (!still && at > 0.0 && now - at < len).then(|| ((now - at) / len) as f32);
        let mut shift = vec2(0.0, 0.0);
        if let Some(p) = live(since, 0.16) {
            shift.y = 8.0 * (1.0 - p) * (1.0 - p);
        }
        if let Some(p) = live(self.refused, 0.18) {
            shift.x = if p < 0.33 { -5.0 * p / 0.33 } else if p < 0.67 { -5.0 + 9.0 * (p - 0.33) / 0.34 } else { 4.0 * (1.0 - p) / 0.33 };
        }
        if self.flash.as_ref().is_some_and(|f| f.1 <= now) {
            self.flash = None;
        }
        let max = (pane.width() - 24.0).max(240.0);
        let s = self.size;
        let mut bottom = pane.max.y - GAP;
        if let Some(a) = avoid.filter(|a| a.is_positive()) {
            let x = pane.center().x;
            let hits = a.max.x > x - s.x / 2.0 - 8.0 && a.min.x < x + s.x / 2.0 + 8.0 && a.max.y > bottom - s.y - 8.0 && a.min.y < bottom + 8.0;
            if hits {
                bottom = a.min.y - 8.0;
            }
        }
        let at = pos2((pane.center().x - s.x / 2.0).round(), (bottom - s.y).round()) + shift;
        let mut hit = None;
        egui::Area::new(id).order(egui::Order::Middle).fixed_pos(at).constrain(false).fade_in(false).show(ctx, |ui| {
            let slot = ui.painter().add(egui::Shape::Noop);
            let size = self.contents(ui, at, m, &t, max, now, live(self.nudged, 0.17), &mut hit);
            let r = Rect::from_min_size(at, size);
            let radius = if m.compact { size.y / 2.0 } else { 14.0 };
            let shadow = egui::Shadow { offset: [0, 8], blur: 28, spread: 0, color: alpha(t.text, 0.16) }.as_shape(r, radius);
            let panel = egui::epaint::RectShape::new(r, radius, chrome::mix(t.bg, t.accent, 0.96), Stroke::new(1.0_f32, t.border_soft), StrokeKind::Inside);
            ui.painter().set(slot, egui::Shape::Vec(vec![shadow.into(), panel.into()]));
            // A click between the keys doesn't reach the page under it.
            ui.interact(r, id.with("back"), Sense::click_and_drag());
            if size != self.size {
                self.size = size;
                ctx.request_repaint();
            }
            let said = ui.allocate_rect(Rect::from_min_size(at, vec2(1.0, 1.0)), Sense::hover());
            said.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Label, true, &self.spoken));
            ctx.accesskit_node_builder(said.id, |n| n.set_live(egui::accesskit::Live::Polite));
        });
        let next = [Some(since + 0.16), Some(self.refused + 0.18), Some(self.nudged + 0.17)].into_iter().flatten().any(|u| u > now) || self.pressed.iter().any(|p| *p > 0.0 && now - p < 0.15);
        if next {
            ctx.request_repaint();
        } else if let Some((_, u)) = &self.flash {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((u - now).max(0.02)));
        }
        (hit, pane.max.y - (bottom - self.size.y) + 12.0)
    }

    #[allow(clippy::too_many_arguments)]
    fn contents(&mut self, ui: &mut egui::Ui, at: Pos2, m: &Model, t: &Tokens, max: f32, now: f64, jump: Option<f32>, hit: &mut Option<Pressed>) -> Vec2 {
        let p = ui.painter().clone();
        let bold = chrome::bold_family();
        let text = |s: &str, size: f32, family: &FontFamily, spacing: f32| p.layout_job(css_job(s, size, family.clone(), Color32::PLACEHOLDER, spacing, 600.0));
        let ui_font = FontFamily::Proportional;
        let (left, right, top, foot) = if m.compact { (12.0, 8.0, 5.0, 5.0) } else { (14.0, 8.0, 9.0, 10.0) };
        // How wide and tall each part is.
        let title = text(&m.title.to_uppercase(), 11.0, &bold, 0.44);
        let note = (!m.note.is_empty()).then(|| text(m.note, 11.0, &ui_font, 0.0));
        let name = if m.compact {
            vec2(title.size().x + note.as_ref().map_or(0.0, |n| n.size().x + 8.0), title.size().y)
        } else {
            vec2(title.size().x.max(note.as_ref().map_or(0.0, |n| n.size().x)), title.size().y + note.as_ref().map_or(0.0, |n| n.size().y + 1.0))
        };
        let chip = (!m.compact && !m.chip.is_empty()).then(|| text(m.chip, 11.0, &ui_font, 0.0));
        let chip_w = chip.as_ref().map_or(0.0, |g| g.size().x + 22.0 + 12.0);
        let n_buttons = if m.tally.is_some() { 3 } else { 2 };
        let buttons_w = n_buttons as f32 * 22.0 + (n_buttons - 1) as f32 * 2.0;
        struct Drawn<'a> {
            cap: &'a Cap,
            key: std::sync::Arc<egui::Galley>,
            act: std::sync::Arc<egui::Galley>,
            w: f32,
        }
        let caps: Vec<Drawn> = if m.compact { Vec::new() } else { m.caps.iter().collect::<Vec<_>>() }
            .into_iter()
            .map(|cap| {
                let done = if cap.state == CapState::Done { "\u{2713} " } else { "" };
                let key = text(&cap.key, 12.5, &bold, 0.0);
                let act = text(&format!("{done}{}", cap.action), 11.5, if cap.tone == Some(Ink::Emphasis) { &bold } else { &ui_font }, 0.0);
                let w = (key.size().x + 18.0).max(34.0).max(act.size().x + 6.0).max(68.0);
                Drawn { cap, key, act, w }
            })
            .collect();
        // The keys, on as many lines as they need.
        let room = max - left - right - name.x - 12.0 - chip_w - 12.0 - buttons_w;
        let mut lines: Vec<(Vec<Drawn>, f32)> = Vec::new();
        for c in caps {
            match lines.last_mut() {
                Some((l, w)) if *w + 4.0 + c.w <= room => {
                    *w += 4.0 + c.w;
                    l.push(c);
                }
                _ => {
                    let w = c.w;
                    lines.push((vec![c], w));
                }
            }
        }
        const CAP_H: f32 = 47.0;
        let caps_w = lines.iter().map(|l| l.1).fold(0.0, f32::max);
        let caps_h = lines.len() as f32 * CAP_H + lines.len().saturating_sub(1) as f32 * 6.0;
        let row_w = name.x + 12.0 + if lines.is_empty() { 0.0 } else { caps_w + 12.0 } + chip_w + buttons_w;
        let row_h = name.y.max(caps_h).max(22.0);
        // The help line; with the keys hidden, only a message.
        let flash = self.flash.as_ref().map(|f| f.0.clone());
        let say = flash.clone().or((!m.compact && !m.hint.is_empty()).then(|| m.hint.clone()));
        let say = say.map(|s| {
            let mut j = css_job(&s, 11.5, if flash.is_some() { FontFamily::Name(crate::fonts::UI_MEDIUM.into()) } else { ui_font.clone() }, if flash.is_some() { t.text } else { t.text_muted }, 0.0, 0.0);
            j.wrap = egui::text::TextWrapping { max_width: (max - left - right).max(200.0), ..Default::default() };
            p.layout_job(j)
        });
        let rows = m.tally.as_ref().filter(|_| self.tally);
        let tally_h = rows.map_or(0.0, |r| (r.len() + 1) as f32 * 19.0 + 14.0);
        let w = left + row_w.max(say.as_ref().map_or(0.0, |g| g.size().x)).max(if rows.is_some() { 330.0 } else { 0.0 }) + right;
        let h = top + tally_h + row_h + say.as_ref().map_or(0.0, |g| g.size().y + 6.0) + foot;
        let inner = w - left - right;
        let mut y = at.y + top;

        if let Some(rows) = rows {
            let head = [["This session".to_string(), "Hover select".into(), "Hat mode".into()]];
            for (i, r) in head.iter().chain(rows).enumerate() {
                let c = if i == 0 { t.text_muted } else { t.text };
                let line = |s: &str| text(s, 11.5, &ui_font, 0.0);
                p.galley(pos2(at.x + left, y), line(&r[0]), c);
                for (s, x) in [(&r[1], inner - 80.0), (&r[2], inner - 6.0)] {
                    let g = line(s);
                    p.galley(pos2(at.x + left + x - g.size().x, y), g, c);
                }
                y += 19.0;
            }
            p.hline(at.x + left..=at.x + left + inner, y + 4.0, Stroke::new(1.0_f32, t.border_soft));
            y += 14.0;
        }

        let mid = y + row_h / 2.0;
        let mut x = at.x + left + (inner - row_w).max(0.0) / 2.0;
        let grow = jump.map_or(1.0, |p| 1.0 + 0.12 * (1.0 - (2.0 * p - 1.0).abs()));
        let title = if grow > 1.0 { text(&m.title.to_uppercase(), 11.0 * grow, &bold, 0.44) } else { title };
        let ty = if m.compact { mid - title.size().y / 2.0 } else { mid - name.y / 2.0 };
        p.galley(pos2(x, ty), title.clone(), t.accent);
        if let Some(n) = note {
            let to = if m.compact { pos2(x + title.size().x + 8.0, mid - n.size().y / 2.0) } else { pos2(x, ty + title.size().y + 1.0) };
            p.galley(to, n, t.warning);
        }
        x += name.x + 12.0;

        let pressed = |i: usize| self.pressed.get(i).is_some_and(|p| *p > 0.0 && now - p < 0.15);
        let mut i = 0;
        for (k, (line, lw)) in lines.iter().enumerate() {
            let mut cx = x + (caps_w - lw) / 2.0;
            let cy = mid - caps_h / 2.0 + k as f32 * (CAP_H + 6.0);
            for d in line {
                draw_cap(&p, t, d.cap, &d.key, &d.act, Rect::from_min_size(pos2(cx, cy), vec2(d.w, CAP_H)), pressed(i), m.highlight);
                cx += d.w + 4.0;
                i += 1;
            }
        }
        if !lines.is_empty() {
            x += caps_w + 12.0;
        }
        if let Some(g) = chip {
            let r = Rect::from_min_size(pos2(x, mid - g.size().y / 2.0 - 3.0), g.size() + vec2(22.0, 6.0));
            p.rect_filled(r, r.height() / 2.0, t.accent_soft);
            p.galley(r.min + vec2(11.0, 3.0), g, t.accent);
            x += r.width() + 12.0;
        }
        let mut button = |ui: &mut egui::Ui, icon: &str, tip: &str| {
            let r = Rect::from_min_size(pos2(x, mid - 11.0), vec2(22.0, 22.0));
            x += 24.0;
            let resp = ui.interact(r, ui.id().with(("mode-button", icon)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
            if resp.hovered() {
                p.circle_filled(r.center(), 11.0, t.hover_strong);
            }
            let c = if resp.hovered() { t.text } else { t.text_muted };
            if icon == "#" {
                p.text(r.center(), egui::Align2::CENTER_CENTER, "#", egui::FontId::new(12.0, FontFamily::Proportional), c);
            } else {
                chrome::paint_icon(ui, r.center(), 13.0, icon, c);
            }
            resp.widget_info(|| egui::WidgetInfo::labeled(egui::WidgetType::Button, true, tip));
            resp.on_hover_text(tip).clicked()
        };
        if m.tally.is_some() && button(ui, "#", "Show the tally for this session") {
            self.tally = !self.tally;
        }
        if button(ui, "settings", &format!("{} settings", m.title)) {
            *hit = Some(Pressed::Settings);
        }
        if button(ui, "close", m.close) {
            *hit = Some(Pressed::Close);
        }
        if let Some(g) = say {
            let to = pos2(at.x + left + (inner - g.size().x) / 2.0, y + row_h + 6.0);
            p.galley(to, g, t.text);
        }
        vec2(w.ceil(), h.ceil())
    }
}

#[allow(clippy::too_many_arguments)]
fn draw_cap(p: &egui::Painter, t: &Tokens, cap: &Cap, key: &std::sync::Arc<egui::Galley>, act: &std::sync::Arc<egui::Galley>, r: Rect, pressed: bool, highlight: Option<Color32>) {
    let dim = if cap.state == CapState::Dim { 0.42 } else { 1.0 };
    let c = |c: Color32| alpha(c, dim);
    let lit = cap.state == CapState::Lit;
    let kw = (key.size().x + 18.0).max(34.0);
    let mut kr = Rect::from_min_size(pos2(r.center().x - kw / 2.0, r.min.y), vec2(kw, 28.0));
    if pressed {
        kr = kr.translate(vec2(0.0, 2.5));
    } else {
        // The key's front edge.
        p.rect_filled(kr.translate(vec2(0.0, 2.5)), 7.0, c(chrome::mix(t.text, t.bg, 0.22)));
    }
    p.rect(kr, 7.0, if lit { t.accent } else { c(t.bg) }, Stroke::new(1.0_f32, if lit { t.accent } else { c(t.border) }), StrokeKind::Inside);
    let on_swatch = Color32::from_rgb(0x14, 0x14, 0x14);
    let kt = Rect::from_center_size(kr.center(), key.size());
    let ink = if lit { t.on_accent } else { t.text };
    match cap.glyph {
        Some(Ink::Highlight) if highlight.is_some() => {
            p.rect_filled(kt.expand2(vec2(3.0, 0.0)), 2.0, c(highlight.unwrap()));
            p.galley(kt.min, key.clone(), c(on_swatch));
        }
        g => {
            p.galley(kt.min, key.clone(), c(ink));
            if g == Some(Ink::Underline) {
                p.hline(kt.x_range(), kt.max.y - 1.0, Stroke::new(1.5_f32, c(ink)));
            } else if g == Some(Ink::Emphasis) {
                p.rect_stroke(kt.expand2(vec2(3.0, 0.0)), 1.0, Stroke::new(1.0_f32, c(ink)), StrokeKind::Outside);
            }
        }
    }
    let at = Rect::from_min_size(pos2(r.center().x - act.size().x / 2.0, r.max.y - act.size().y), act.size());
    match cap.tone {
        Some(Ink::Highlight) if highlight.is_some() => {
            p.rect_filled(at.expand2(vec2(3.0, 0.0)), 2.0, c(highlight.unwrap()));
            p.galley(at.min, act.clone(), c(on_swatch));
        }
        tone => {
            let col = if cap.state == CapState::Done { success(t) } else { t.text_secondary };
            p.galley(at.min, act.clone(), c(col));
            if tone == Some(Ink::Underline) {
                p.hline(at.x_range(), at.max.y - 1.0, Stroke::new(1.0_f32, c(col)));
            }
        }
    }
}

/// `--pmd-c-success`.
fn success(t: &Tokens) -> Color32 {
    if t.bg.r() < 128 { Color32::from_rgb(0x22, 0xc5, 0x5e) } else { Color32::from_rgb(0x16, 0xa3, 0x4a) }
}
