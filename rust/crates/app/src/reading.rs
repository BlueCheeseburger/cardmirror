//! Reading in a round: read-time readouts (`live-read-time.ts`), the Word
//! Count dialog (`word-count-ui.ts`), and the speech / prep timer panel
//! with its pace line (`timer-ui.ts`, `timer-pace.ts`).

use std::collections::BTreeMap;

use cardmirror_core::readtime::{format_number, format_secs, format_time_for, read_seconds, Reader, ReadCounts};
use cardmirror_core::timer::{self, Mode, Profile, Timer};
use eframe::egui::{self, Color32, RichText};
use serde::{Deserialize, Serialize};

use crate::editor::Editor;

pub const ORDERS: [(&str, &str); 6] = [
    ("doc-container-remaining", "Doc · Card · Left"),
    ("doc-remaining-container", "Doc · Left · Card"),
    ("container-doc-remaining", "Card · Doc · Left"),
    ("container-remaining-doc", "Card · Left · Doc"),
    ("remaining-doc-container", "Left · Doc · Card"),
    ("remaining-container-doc", "Left · Card · Doc"),
];

const AFF_STD: Color32 = Color32::from_rgb(0x1E, 0x6F, 0xCC);
const NEG_STD: Color32 = Color32::from_rgb(0xC5, 0x30, 0x30);

/// The Aff / Neg prep colors; Okabe-Ito blue and vermillion with the
/// color-vision palette on.
#[allow(non_snake_case)]
pub fn AFF() -> Color32 {
    if crate::chrome::color_vision() { Color32::from_rgb(0x00, 0x72, 0xB2) } else { AFF_STD }
}
#[allow(non_snake_case)]
pub fn NEG() -> Color32 {
    if crate::chrome::color_vision() { Color32::from_rgb(0xD5, 0x5E, 0x00) } else { NEG_STD }
}

/// Read-time and timer settings, with the TS defaults.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadingSettings {
    /// `timerCompact` (set from Settings each frame): no preset buttons.
    #[serde(skip)]
    pub timer_compact: bool,
    pub readers: Vec<Reader>,
    pub live_doc: bool,
    pub live_container: bool,
    pub live_remaining: bool,
    pub live_selection: bool,
    pub order_edit: String,
    pub order_read: String,
    /// Default read-time speed: lay.
    pub default_lay: bool,
    pub timer_profile: String,
    pub profiles: BTreeMap<String, Profile>,
    pub speech_presets: Vec<f64>,
    pub show_fourth_preset: bool,
    pub prep_minutes: f64,
    pub flash: bool,
    pub flash_secs: Vec<u32>,
    /// Audible alerts at the same points, and a double beep at 0:00
    /// (`timerSoundEnabled`, off by default; `timerSoundVolume` 0–100).
    pub sound: bool,
    pub sound_volume: f32,
    pub pace_guides: bool,
    /// "both", "text" (A: / N:) or "color".
    pub prep_label: String,
    /// The Auto-Scroll button also starts the speech clock, and pausing the
    /// clock stops Auto-Scroll (`autoScrollWithTimer`).
    pub auto_scroll_with_timer: bool,
    pub timer: Timer,
    /// The shared timer this app is in, and this install's id in it.
    pub timer_link: Option<crate::sharedtimer::Link>,
    pub timer_machine: String,
    /// Its connection, for the icon under \u{21bb}; and a click on that icon.
    #[serde(skip)]
    pub timer_online: bool,
    #[serde(skip)]
    pub timer_menu: bool,
    #[serde(skip)]
    pub flash_text: Option<String>,
}

impl Default for ReadingSettings {
    fn default() -> Self {
        let profiles = timer::PROFILES.iter().map(|(id, _)| (id.to_string(), timer::default_profile(id))).collect();
        ReadingSettings {
            timer_compact: false,
            readers: cardmirror_core::readtime::default_readers(),
            live_doc: true,
            live_container: true,
            live_remaining: false,
            live_selection: false,
            order_edit: ORDERS[0].0.into(),
            order_read: ORDERS[0].0.into(),
            default_lay: false,
            timer_profile: "college".into(),
            profiles,
            speech_presets: vec![3.0, 6.0, 9.0, 12.0],
            show_fourth_preset: false,
            prep_minutes: 10.0,
            flash: true,
            flash_secs: vec![5, 3, 1],
            sound: false,
            sound_volume: 70.0,
            pace_guides: true,
            prep_label: "both".into(),
            auto_scroll_with_timer: false,
            timer: Timer::default(),
            timer_link: None,
            timer_machine: crate::sharedtimer::machine_id(),
            timer_online: false,
            timer_menu: false,
            flash_text: None,
        }
    }
}

pub fn now_ms() -> i64 {
    chrono::Utc::now().timestamp_millis()
}

impl ReadingSettings {
    /// Any of the two readers shown live has a lay rate (`hasLaySpeeds`).
    pub fn has_lay(&self) -> bool {
        self.readers.iter().take(2).any(Reader::has_lay)
    }

    /// "Left" sits under the timer instead of in the bar (`leftShownUnderTimer`).
    pub fn left_under_timer(&self) -> bool {
        self.pace_guides && self.live_remaining && self.timer.visible && !self.timer.popped_out
    }

    /// `applyTimerProfile`: its presets and prep total, prep refilled.
    pub fn apply_profile(&mut self, id: &str) {
        self.timer_profile = id.into();
        let p = self.profiles.get(id).cloned().unwrap_or_else(|| timer::default_profile(id));
        self.speech_presets = p.speech_presets;
        self.prep_minutes = p.prep_minutes;
        self.timer.reset((p.prep_minutes * 60_000.0) as i64);
    }

    fn reader_parts(&self, c: ReadCounts, lay: bool) -> Vec<String> {
        self.readers.iter().take(2).map(|r| format!("{}: {}", r.name, format_time_for(c, r, lay))).collect()
    }

    /// The bar's segments in the chosen order (`refreshWordCount`).
    pub fn readout(&self, e: &Editor, sel_label: &str) -> String {
        let lay = e.lay;
        let sel = e.selection_counts();
        let primary = if let Some(c) = sel.filter(|_| self.live_selection) {
            let mut p = vec![format!("{sel_label}: {}", format_number(c.total()))];
            p.extend(self.reader_parts(c, lay));
            Some(p.join(" · "))
        } else if self.live_doc {
            let mut p = if self.live_container { vec!["Doc".to_string()] } else { vec![] };
            p.extend(self.reader_parts(e.read_table().whole(), lay));
            Some(p.join(" · "))
        } else {
            None
        };
        let container = if !self.live_container {
            None
        } else if let Some(c) = sel {
            (!self.live_selection).then(|| {
                let mut p = vec![format!("Sel: {}", format_number(c.total()))];
                p.extend(self.reader_parts(c, lay));
                p.join(" · ")
            })
        } else {
            e.container_counts().map(|(label, c)| {
                let mut p = vec![format!("{label}: {}", format_number(c.total()))];
                p.extend(self.reader_parts(c, lay));
                p.join(" · ")
            })
        };
        let remaining = (self.live_remaining && !self.left_under_timer()).then(|| {
            let mut p = vec!["Left".to_string()];
            p.extend(self.reader_parts(e.remaining_counts(), lay));
            p.join(" · ")
        });
        let order = if e.read_mode { &self.order_read } else { &self.order_edit };
        let order = if ORDERS.iter().any(|o| o.0 == order) { order.as_str() } else { ORDERS[0].0 };
        order
            .split('-')
            .filter_map(|id| match id {
                "doc" => primary.clone(),
                "container" => container.clone(),
                _ => remaining.clone(),
            })
            .collect::<Vec<_>>()
            .join(" | ")
    }

    /// The readout as a clickable label: click switches flow ↔ lay.
    pub fn readout_ui(&self, ui: &mut egui::Ui, e: &mut Editor, sel_label: &str) {
        let text = self.readout(e, sel_label);
        if text.is_empty() {
            return;
        }
        let tk = crate::chrome::tokens_ui(ui);
        let color = if e.lay { tk.accent } else { ui.visuals().widgets.noninteractive.fg_stroke.color };
        let can = e.lay || self.has_lay();
        // Underlined under the pointer when a click would change it (`.pmd-wc-lay-capable:hover`).
        let r = crate::chrome::link_label(ui, RichText::new(text), color, color, can);
        let r = if can { r.on_hover_text(if e.lay { "Lay-speaking times — click for flow" } else { "Click for lay-speaking times" }) } else { r };
        if r.clicked() && can {
            e.lay = !e.lay;
        }
    }

    /// The speech-clock pace input for the target document (`computeExpectedPos`).
    pub fn pace_for(&self, e: &Editor, now: i64) -> Option<(f64, Reader, bool)> {
        // Not during cross-ex (`paceBarSkipsClock`).
        if !self.pace_guides || !self.timer.speech_started(now) || self.timer.is_cross_ex(&self.speech_presets) {
            return None;
        }
        let r = self.readers.first()?.clone();
        let total = read_seconds(e.read_table().whole(), &r, e.lay)?;
        let secs = timer::expected_read_sec(self.timer.visible_ms(now) as f64 / 1000.0, total, self.timer.speech_total_ms as f64 / 1000.0)?;
        Some((secs, r, e.lay))
    }
}

/// The pace line under the timer (`paceRowModel`): "Left m:ss" and the verdict.
pub fn pace_row(rs: &ReadingSettings, e: Option<&Editor>, now: i64) -> Option<(String, Option<(timer::Verdict, f64, f64)>, String)> {
    if !rs.left_under_timer() {
        return None;
    }
    let (e, r) = (e?, rs.readers.first()?);
    let need = read_seconds(e.remaining_counts(), r, e.lay);
    let left = format!("Left {}", need.map_or("—".into(), format_secs_round));
    let mut tip = format!("{}'s read time for what's left in the document", r.name);
    let mut verdict = None;
    if let (true, Some(need)) = (rs.timer.speech_countdown_running(), need) {
        let total = read_seconds(e.read_table().whole(), r, e.lay);
        let paced = timer::paced_need(need, total, rs.timer.speech_total_ms as f64 / 1000.0);
        let clock = rs.timer.visible_ms(now) as f64 / 1000.0;
        let (v, d) = timer::pace_verdict(clock, paced);
        let off = if v == timer::Verdict::OnTime { String::new() } else { format!(" {}{}", if d < 0.0 { "−" } else { "+" }, format_secs_round(d.abs())) };
        tip = format!("{tip}\n{}{off}. {} needs {} for what's left; {} on the clock.", v.label(), r.name, format_secs_round(paced), format_secs_round(clock));
        verdict = Some((v, d, timer::pace_hue(d, paced)));
    }
    Some((left, verdict, tip))
}

/// "M:SS", rounded (`formatSeconds` in `timer-pace.ts`).
fn format_secs_round(s: f64) -> String {
    let t = s.max(0.0).round() as u64;
    format!("{}:{:02}", t / 60, t % 60)
}

/// The timer panel (`#timer-panel`): reset over the pop-out button, the big
/// display (click to edit when paused), start / pause and the speech presets,
/// Aff / Neg prep. Drawn at `at`, its top left; returns its width.
pub fn timer_panel(ui: &mut egui::Ui, at: egui::Pos2, rs: &mut ReadingSettings, pace: Option<(String, Option<(timer::Verdict, f64, f64)>, String)>, popout: bool) -> f32 {
    use crate::chrome::{self, css_job};
    use egui::{pos2, vec2, FontFamily, Rect, Sense, Stroke};
    const ROW: f32 = 23.2;
    const FULL: f32 = ROW * 2.0 + 2.0;
    let now = now_ms();
    rs.timer.check_expired(now);
    let t = rs.timer.clone();
    let tk = chrome::tokens_ui(ui);
    let dark = ui.visuals().dark_mode;
    let up = t.is_stopwatch();
    let p = ui.painter().clone();
    let digits = || FontFamily::Name(crate::fonts::UI_HEAVY.into());
    let semi = chrome::bold_family;
    // A button of the panel: its face, and centered text.
    let face = |ui: &egui::Ui, r: Rect, tip: &str, border: Color32, fill: Color32| {
        let resp = ui.interact(r, egui::Id::new(("timer", popout, r.min.x as i32, r.min.y as i32)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
        p.rect(r, 3.0, if resp.hovered() { tk.hover } else { fill }, Stroke::new(1.0_f32, border), egui::StrokeKind::Inside);
        if tip.is_empty() { resp } else { resp.on_hover_text(tip) }
    };
    let centered = |r: Rect, text: &str, size: f32, fam: FontFamily, color: Color32| {
        let g = p.layout_job(css_job(text, size, fam, color, 0.0, f32::INFINITY));
        p.galley(r.center() - g.size() / 2.0, g, color);
    };
    let mut x = at.x;
    let y = at.y;

    // Reset, with the pop-out under it.
    let r = Rect::from_min_size(pos2(x, y), vec2(27.2, ROW));
    let reset = face(ui, r, "Reset all timers", tk.border, tk.bg);
    let mut on_sync = false;
    if let Some(link) = &rs.timer_link {
        // \u{21bb} moves up for the shared-timer icon.
        centered(Rect::from_min_size(r.min, vec2(r.width(), 14.5)), "\u{21bb}", 9.92, FontFamily::Proportional, tk.text);
        let s = Rect::from_center_size(pos2(r.center().x, r.min.y + 17.0), vec2(6.4, 6.4));
        let col = if rs.timer_online { tk.text_secondary } else if dark { Color32::from_rgb(0xE0, 0xB0, 0x70) } else { Color32::from_rgb(0xB7, 0x79, 0x1F) };
        sync_icon(&p, s, col, !rs.timer_online);
        let whose = if link.host { "Your shared timer".to_string() } else { format!("{}'s shared timer", if link.host_name.is_empty() { "A partner" } else { &link.host_name }) };
        let tip = if rs.timer_online {
            format!("{whose}: everyone sees the same time. Click to leave{}.", if link.host { " or end it" } else { "" })
        } else {
            format!("{whose}, offline: your timer keeps counting, and changes sync when you reconnect. Click to leave.")
        };
        let sr = ui.interact(s.expand(3.0), egui::Id::new(("timer-sync", popout)), Sense::click()).on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand);
        if sr.clicked() {
            rs.timer_menu = true;
        }
        on_sync = sr.hovered();
    } else {
        centered(r, "\u{21bb}", 16.0, FontFamily::Proportional, tk.text);
    }
    if reset.clicked() && !on_sync {
        rs.timer.reset((rs.prep_minutes * 60_000.0) as i64);
    }
    let r = Rect::from_min_size(pos2(x, y + ROW + 2.0), vec2(27.2, ROW));
    if face(ui, r, if popout { "Pop timer back into CardMirror" } else { "Pop timer out into a floating window" }, tk.border, tk.bg).clicked() {
        rs.timer.popped_out = !popout;
        rs.timer.visible = true;
    }
    centered(r, if popout { "\u{21f2}" } else { "\u{21f1}" }, 12.8, FontFamily::Proportional, tk.text_secondary);
    x += 29.2;

    let four = rs.show_fourth_preset;
    let play = |ui: &egui::Ui, r: Rect, rs: &mut ReadingSettings| {
        let (fill, col) = if t.running { (tk.accent, Color32::WHITE) } else { (tk.bg, tk.text) };
        let resp = face(ui, r, "Start or pause", tk.border, fill);
        if t.running && !resp.hovered() || !t.running {
            let c = r.center();
            if t.running {
                for dx in [-3.2, 1.2] {
                    p.rect_filled(Rect::from_min_size(pos2(c.x + dx, c.y - 4.0), vec2(2.2, 8.0)), 0.0, col);
                }
            } else {
                p.add(egui::Shape::convex_polygon(vec![pos2(c.x - 3.6, c.y - 3.9), pos2(c.x + 4.2, c.y), pos2(c.x - 3.6, c.y + 3.9)], col, Stroke::NONE));
            }
        } else {
            let c = r.center();
            for dx in [-3.2, 1.2] {
                p.rect_filled(Rect::from_min_size(pos2(c.x + dx, c.y - 4.0), vec2(2.2, 8.0)), 0.0, tk.text);
            }
        }
        if resp.clicked() {
            rs.timer.toggle(now);
        }
    };
    if four {
        play(ui, Rect::from_min_size(pos2(x, y), vec2(27.2, FULL)), rs);
        x += 29.2;
    }

    // The big display, or the box to type a time in.
    let mut label = timer::format_ms(t.visible_ms(now), up);
    let prep = matches!(t.mode, Mode::AffPrep | Mode::NegPrep);
    if prep && rs.prep_label != "color" {
        label = format!("{}{label}", if t.mode == Mode::AffPrep { "A: " } else { "N: " });
    }
    let expired = t.expired.is_some() && t.expired == Some(t.mode);
    let mut col = tk.text;
    if prep && rs.prep_label != "text" {
        col = if t.mode == Mode::AffPrep { AFF() } else { NEG() };
    }
    if expired {
        col = Color32::WHITE;
    }
    let mut job = egui::text::LayoutJob::default();
    let f = |size: f32| egui::TextFormat { font_id: egui::FontId::new(size, digits()), color: col, extra_letter_spacing: 0.03 * size, ..Default::default() };
    if up {
        job.append("\u{25b2}", 0.0, f(10.12));
        job.append(&label, 2.5, f(18.4));
    } else {
        job.append(&label, 0.0, f(18.4));
    }
    let g = p.layout_job(job);
    let w = (g.size().x + 13.2).max(51.2);
    let r = Rect::from_min_size(pos2(x, y), vec2(w, FULL));
    if let Some(text) = rs.flash_text.as_mut() {
        p.rect(r, 3.0, tk.bg, Stroke::new(2.0_f32, tk.accent), egui::StrokeKind::Inside);
        let e = ui.put(r.shrink2(vec2(5.0, 13.0)), egui::TextEdit::singleline(text).frame(false).margin(0).horizontal_align(egui::Align::Center).font(egui::FontId::new(18.4, digits())));
        e.request_focus();
        let commit = ui.input(|i| i.key_pressed(egui::Key::Enter) || (i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !r.contains(p))));
        if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
            rs.flash_text = None;
        } else if commit {
            if let Some(ms) = timer::parse_time(text) {
                rs.timer.set_active_ms(ms);
            }
            rs.flash_text = None;
        }
    } else {
        p.rect(r, 3.0, if expired { NEG() } else { tk.bg }, Stroke::new(1.0_f32, tk.border), egui::StrokeKind::Inside);
        // The alert: a red pulse behind the time, 0.6 s each.
        if rs.flash && t.in_flash_window(now, &rs.flash_secs) && !expired {
            let k = (now % 600) as f32 / 600.0;
            p.rect_filled(r.shrink(1.0), 2.0, NEG().gamma_multiply((k * std::f32::consts::PI).sin().powi(2)));
        }
        let mut tip = if up { "Counting up \u{2014} click to edit when paused".to_string() } else { "Click to edit when paused".to_string() };
        let dy = if let Some((left, _, about)) = &pace {
            tip = format!("{about}\n{tip}");
            let l = p.layout_job(css_job(left, 8.0, semi(), tk.text_muted, 0.0, w - 4.8));
            let lw = l.size().x;
            p.galley(pos2(r.center().x - lw / 2.0, r.max.y - 3.2 - 8.0 - 1.0), l, tk.text_muted);
            -4.0
        } else {
            0.0
        };
        p.galley(r.center() + vec2(0.0, dy) - g.size() / 2.0, g, col);
        let resp = ui.interact(r, egui::Id::new(("timer-display", popout)), Sense::click()).on_hover_cursor(egui::CursorIcon::Text).on_hover_text(tip);
        if resp.clicked() && !t.running {
            rs.flash_text = Some(timer::format_ms(t.visible_ms(now), up));
        }
    }
    x += w + 2.0;

    // Start, then the presets (four: a square of their own).
    let cell = |c: usize, r: usize| Rect::from_min_size(pos2(x + c as f32 * 29.2, y + r as f32 * (ROW + 2.0)), vec2(27.2, ROW));
    if !four || rs.timer_compact {
        play(ui, cell(0, 0), rs);
    }
    // Compact: Start alone, no preset buttons.
    let places = if rs.timer_compact { vec![] } else if four { vec![(0, 0), (1, 0), (0, 1), (1, 1)] } else { vec![(1, 0), (0, 1), (1, 1)] };
    for (k, (c, row)) in places.into_iter().enumerate() {
        let Some(&m) = rs.speech_presets.get(k) else { continue };
        let label = if m.fract() == 0.0 { format!("{m:.0}") } else { format!("{m}") };
        let r = cell(c, row);
        let resp = face(ui, r, timer::PRESET_NAMES[k], tk.border, tk.bg);
        centered(r, &label, 10.88, semi(), tk.text);
        if resp.clicked() {
            rs.timer.load_preset(m, now);
        }
    }
    x += if rs.timer_compact { 29.2 } else { 58.4 };

    // Prep.
    let wide = if rs.prep_label == "color" { 42.6 } else { 56.4 };
    for (row, aff, mode) in [(0, true, Mode::AffPrep), (1, false, Mode::NegPrep)] {
        let r = Rect::from_min_size(pos2(x, y + row as f32 * (ROW + 2.0)), vec2(wide, ROW));
        let col = if rs.prep_label == "text" { tk.text } else if aff { AFF() } else { NEG() };
        let active = t.mode == mode;
        let border = if rs.prep_label == "text" { tk.border } else { col };
        let resp = face(ui, r, if aff { "Affirmative prep" } else { "Negative prep" }, border, if active { tk.surface } else { tk.bg });
        if active {
            p.rect_stroke(r.shrink(1.0), 2.0, Stroke::new(1.0_f32, col), egui::StrokeKind::Inside);
        }
        let time = timer::format_ms(t.prep_ms(aff, now), false);
        let text = if rs.prep_label == "color" { time } else { format!("{} {time}", if aff { "A:" } else { "N:" }) };
        centered(r, &text, 10.88, semi(), col);
        if resp.clicked() {
            rs.timer.select(mode, now);
        }
    }
    x + wide - at.x
}

/// The timer's width before it is drawn (`timer_panel` draws at a point).
pub fn timer_width(ui: &egui::Ui, rs: &ReadingSettings) -> f32 {
    ui.data(|d| d.get_temp::<f32>(egui::Id::new("timer-width"))).unwrap_or(if rs.show_fourth_preset { 232.0 } else { 203.0 })
}

/// Two arrows chasing each other, crossed out while offline.
fn sync_icon(p: &egui::Painter, r: egui::Rect, col: Color32, crossed: bool) {
    let k = r.width() / 16.0;
    let c = r.center();
    let s = egui::Stroke::new(1.7 * k, col);
    let arc = |from: f32, to: f32| -> Vec<egui::Pos2> { (0..=10).map(|i| c + 5.3 * k * egui::Vec2::angled((from + (to - from) * i as f32 / 10.0).to_radians())).collect() };
    p.add(egui::Shape::line(arc(205.0, 360.0), s));
    p.add(egui::Shape::line(arc(25.0, 180.0), s));
    let q = |x: f32, y: f32| r.min + egui::vec2(x, y) * k;
    p.add(egui::Shape::line(vec![q(3.0, 2.5), q(3.0, 5.0), q(5.5, 5.0)], s));
    p.add(egui::Shape::line(vec![q(13.0, 13.5), q(13.0, 11.0), q(10.5, 11.0)], s));
    if crossed {
        p.line_segment([q(2.5, 2.5), q(13.5, 13.5)], s);
    }
}

/// The Word Count dialog (Σ): every reader's flow and lay time for the
/// document or the selection.
pub fn word_count_window(ctx: &egui::Context, open: &mut bool, e: &Editor, rs: &ReadingSettings) {
    crate::chrome::big_dialog(ctx, "word-count", "Word Count Selection", open, |ui| {
        let sel = e.selection_counts();
        let c = sel.unwrap_or_else(|| e.read_table().whole());
        let cards = cardmirror_core::readtime::count_cards(&e.doc, sel.map(|_| (e.sel.from(), e.sel.to())));
        let card_label = format!("{} {}", format_number(cards), if cards == 1 { "card" } else { "cards" });
        ui.label(RichText::new(format!("{}: {} read-aloud words \u{b7} {card_label}", if sel.is_some() { "Selection" } else { "Full document" }, format_number(c.total()))).size(15.2));
        ui.add_space(10.0);
        if rs.readers.is_empty() {
            ui.label("No readers configured. Add some in Settings.");
            return;
        }
        let rate = |w: f64, t: Option<f64>| match t {
            Some(t) => format!("{w} / {t}"),
            None => format!("{w}"),
        };
        let rows: Vec<Vec<String>> = rs
            .readers
            .iter()
            .map(|r| {
                vec![
                    r.name.clone(),
                    rate(r.wpm, r.tag_wpm),
                    format_time_for(c, r, false),
                    if r.has_lay() { rate(r.lay_wpm.unwrap(), r.lay_tag_wpm) } else { "\u{2014}".into() },
                    if r.has_lay() { format_time_for(c, r, true) } else { "\u{2014}".into() },
                ]
            })
            .collect();
        crate::chrome::table(ui, &["Reader", "Flow WPM", "Flow time", "Lay WPM", "Lay time"], &rows);
        let _ = format_secs;
    });
}

/// Settings: readers, the live readouts, and the timer.
/// The readers table (Settings → General → Word counts).
pub fn readers_editor(ui: &mut egui::Ui, rs: &mut ReadingSettings) {
    let opt = |ui: &mut egui::Ui, v: &mut Option<f64>, hint: &str| {
        let mut s = v.map(|x| format!("{x}")).unwrap_or_default();
        if ui.add(egui::TextEdit::singleline(&mut s).hint_text(hint).desired_width(44.0)).changed() {
            *v = s.trim().parse::<f64>().ok().filter(|x| *x > 0.0);
        }
    };
    let mut remove = None;
    let mut up = None;
    egui::Grid::new("readers").show(ui, |ui| {
        for h in ["Name", "WPM", "Tags", "Lay", "Lay tags", ""] {
            ui.label(RichText::new(h).small());
        }
        ui.end_row();
        for (k, r) in rs.readers.iter_mut().enumerate() {
            ui.add(egui::TextEdit::singleline(&mut r.name).desired_width(120.0).clip_text(false));
            ui.add(egui::DragValue::new(&mut r.wpm).range(1.0..=1000.0));
            opt(ui, &mut r.tag_wpm, "same");
            opt(ui, &mut r.lay_wpm, "—");
            opt(ui, &mut r.lay_tag_wpm, "same");
            ui.horizontal(|ui| {
                if k > 0 && ui.small_button("Up").on_hover_text("Move up").clicked() {
                    up = Some(k);
                }
                if ui.small_button("×").clicked() {
                    remove = Some(k);
                }
            });
            ui.end_row();
        }
    });
    if let Some(k) = remove {
        rs.readers.remove(k);
    }
    if let Some(k) = up {
        rs.readers.swap(k, k - 1);
    }
    if ui.button("+ Add reader").clicked() {
        rs.readers.push(Reader::new(&format!("Reader {}", rs.readers.len() + 1), 250.0));
    }
}

/// The active timer profile's durations (Settings → General → Timer).
pub fn timer_durations(ui: &mut egui::Ui, rs: &mut ReadingSettings) {
    let id = rs.timer_profile.clone();
    let mut changed = false;
    if let Some(p) = rs.profiles.get_mut(&id) {
        ui.horizontal_wrapped(|ui| {
            for m in p.speech_presets.iter_mut() {
                changed |= ui.add(egui::DragValue::new(m).range(0.0..=120.0).speed(0.25)).changed();
            }
            ui.label("Prep per side (min):");
            changed |= ui.add(egui::DragValue::new(&mut p.prep_minutes).range(0.0..=60.0).speed(0.25)).changed();
        });
    }
    if changed {
        let p = rs.profiles[&id].clone();
        rs.speech_presets = p.speech_presets;
        rs.prep_minutes = p.prep_minutes;
        rs.timer.prep_total_ms = (p.prep_minutes * 60_000.0) as i64;
    }
}

/// The Auto-Scroll speed popup (`auto-scroll-speed-popup.ts`): a 232 px
/// card at the bottom right with the pace in words per minute between
/// slower / faster buttons (Shift: steps of 50), and Stop. Drag it to move
/// it; it stays where you leave it.
pub fn speed_card(ctx: &egui::Context, e: &mut Editor) {
    let Some(a) = e.auto_scroll.as_ref() else { return };
    let (wpm, following) = (a.wpm(), a.following());
    let t = crate::chrome::tokens(ctx);
    let mut stop = false;
    let mut delta = 0;
    let scr = ctx.screen_rect();
    let (w, h) = (232.0, 107.0);
    let shift = ctx.input(|i| i.modifiers.shift);
    let step = if shift { 50 } else { 10 };
    // Where it sits, as an offset from the bottom-right corner (the
    // desktop's right: 20px; bottom: 44px), kept between runs.
    let off_id = egui::Id::new("auto-scroll-popup-offset");
    let mut off: egui::Vec2 = ctx.data_mut(|d| d.get_persisted(off_id)).unwrap_or(egui::vec2(-20.0, -44.0));
    off.x = off.x.clamp(-(scr.width() - w - 8.0).max(0.0), -8.0);
    off.y = off.y.clamp(-(scr.height() - h - 8.0).max(0.0), -8.0);
    let mut moved = false;
    egui::Area::new(egui::Id::new("auto-scroll-popup"))
        .order(egui::Order::Foreground)
        .anchor(egui::Align2::RIGHT_BOTTOM, off)
        .show(ctx, |ui| {
            egui::Frame::new()
                .fill(t.bg)
                .stroke(egui::Stroke::new(1.0_f32, t.border))
                .corner_radius(10)
                .inner_margin(egui::Margin { left: 10, right: 10, top: 8, bottom: 10 })
                .shadow(egui::epaint::Shadow { offset: [0, 6], blur: 22, spread: 0, color: Color32::from_black_alpha(56) })
                .show(ui, |ui| {
                    let grab = ui.interact(egui::Rect::from_min_size(ui.cursor().min - egui::vec2(10.0, 8.0), egui::vec2(w, h)), egui::Id::new("auto-scroll-popup-drag"), egui::Sense::drag());
                    if grab.dragged() {
                        off += grab.drag_delta();
                        moved = true;
                    }
                    ui.set_width(w - 20.0);
                    ui.spacing_mut().item_spacing = egui::vec2(8.0, 0.0);
                    // Head: AUTO-SCROLL · Following the timer / Your pace.
                    ui.horizontal(|ui| {
                        let spaced: String = "AUTO-SCROLL".chars().flat_map(|c| [c, '\u{200A}']).collect();
                        ui.label(crate::chrome::bold(spaced.trim_end()).size(10.9).color(t.text));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            ui.label(RichText::new(if following { "Following the timer" } else { "Your pace" }).size(11.2).color(t.text_muted));
                        });
                    });
                    ui.add_space(6.0);
                    let arrow = |ui: &mut egui::Ui, glyph: &str, tip: &str| -> bool {
                        let (rect, r) = ui.allocate_exact_size(egui::vec2(34.0, 34.0), egui::Sense::click());
                        let fill = if r.hovered() { t.surface_alt } else { t.surface };
                        ui.painter().rect(rect, 7.0, fill, egui::Stroke::new(1.0_f32, t.border), egui::StrokeKind::Inside);
                        ui.painter().text(rect.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(13.0), t.text);
                        r.on_hover_text(tip).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                    };
                    ui.horizontal(|ui| {
                        if arrow(ui, "\u{25C0}", "Slower (Shift: more)") {
                            delta = -step;
                        }
                        let mid = ui.available_width() - 34.0 - 8.0;
                        ui.allocate_ui_with_layout(egui::vec2(mid, 34.0), egui::Layout::top_down(egui::Align::Center), |ui| {
                            ui.spacing_mut().item_spacing.y = 0.0;
                            ui.label(crate::chrome::bold(wpm.to_string()).size(20.0).color(t.text));
                            ui.label(RichText::new("words per minute").size(10.9).color(t.text_muted));
                        });
                        if arrow(ui, "\u{25B6}", "Faster (Shift: more)") {
                            delta = step;
                        }
                    });
                    ui.add_space(8.0);
                    ui.horizontal(|ui| {
                        ui.label(RichText::new("Shift: bigger steps").size(10.9).color(t.text_muted));
                        ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                            let b = egui::Button::new(RichText::new("Stop").size(12.0).color(t.text)).stroke(egui::Stroke::new(1.0_f32, t.border)).corner_radius(6).min_size(egui::vec2(0.0, 22.0));
                            if crate::chrome::fill_btn(ui, true, b, t.bg).on_hover_text("Stop Auto-Scroll").clicked() {
                                stop = true;
                            }
                        });
                    });
                });
        });
    if moved {
        ctx.data_mut(|d| d.insert_persisted(off_id, off));
    }
    if delta != 0 {
        e.adjust_auto_scroll(delta);
    }
    if stop {
        e.stop_auto_scroll();
    }
}
