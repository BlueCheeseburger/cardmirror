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

pub const AFF: Color32 = Color32::from_rgb(0x1E, 0x6F, 0xCC);
pub const NEG: Color32 = Color32::from_rgb(0xC5, 0x30, 0x30);

/// Read-time and timer settings, with the TS defaults.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct ReadingSettings {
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
    #[serde(skip)]
    pub flash_text: Option<String>,
}

impl Default for ReadingSettings {
    fn default() -> Self {
        let profiles = timer::PROFILES.iter().map(|(id, _)| (id.to_string(), timer::default_profile(id))).collect();
        ReadingSettings {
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
        let rt = if e.lay { RichText::new(text).color(Color32::from_rgb(0x2F, 0x6F, 0xEB)) } else { RichText::new(text) };
        let can = e.lay || self.has_lay();
        let r = ui.add(egui::Label::new(rt).sense(if can { egui::Sense::click() } else { egui::Sense::hover() }));
        let r = if can { r.on_hover_text(if e.lay { "Lay-speaking times — click for flow" } else { "Click for lay-speaking times" }) } else { r };
        if r.clicked() && can {
            e.lay = !e.lay;
        }
    }

    /// The speech-clock pace input for the target document (`computeExpectedPos`).
    pub fn pace_for(&self, e: &Editor, now: i64) -> Option<(f64, Reader, bool)> {
        if !self.pace_guides || !self.timer.speech_started(now) {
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
    let mut tip = format!("{}'s read time for what's left in the speech document", r.name);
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

/// HSL (s 70%, l 45%) → RGB, for the pace dot.
fn hue_color(h: f64) -> Color32 {
    let (s, l) = (0.7, 0.45);
    let c = (1.0 - (2.0 * l - 1.0f64).abs()) * s;
    let hp = h / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let f = |v: f64| ((v + m) * 255.0).round() as u8;
    Color32::from_rgb(f(r), f(g), f(b))
}

/// The timer panel: reset, the big display (click to edit when paused),
/// start / pause, the speech presets, Aff / Neg prep, pop out / in.
pub fn timer_panel(ui: &mut egui::Ui, rs: &mut ReadingSettings, pace: Option<(String, Option<(timer::Verdict, f64, f64)>, String)>, popout: bool) {
    let now = now_ms();
    rs.timer.check_expired(now);
    let t = rs.timer.clone();
    let up = t.is_stopwatch();
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 3.0;
        if ui.small_button("↻").on_hover_text("Reset all timers").clicked() {
            rs.timer.reset((rs.prep_minutes * 60_000.0) as i64);
        }
        ui.vertical(|ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            // The big display, or the edit box while editing.
            if let Some(text) = rs.flash_text.as_mut() {
                let r = ui.add(egui::TextEdit::singleline(text).desired_width(70.0).font(egui::TextStyle::Heading));
                r.request_focus();
                let commit = ui.input(|i| i.key_pressed(egui::Key::Enter)) || r.lost_focus();
                if ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    rs.flash_text = None;
                } else if commit {
                    if let Some(ms) = timer::parse_time(text) {
                        rs.timer.set_active_ms(ms);
                    }
                    rs.flash_text = None;
                }
            } else {
                let mut label = timer::format_ms(t.visible_ms(now), up);
                if up {
                    label = format!("▲{label}");
                }
                let prep = matches!(t.mode, Mode::AffPrep | Mode::NegPrep);
                if prep && rs.prep_label != "color" {
                    label = format!("{}{label}", if t.mode == Mode::AffPrep { "A:" } else { "N:" });
                }
                let flashing = rs.flash && t.in_flash_window(now, &rs.flash_secs) && (now / 250) % 2 == 0;
                let expired = t.expired.is_some() && t.expired == Some(t.mode);
                let mut rt = RichText::new(label).size(22.0).strong().monospace();
                if expired || flashing {
                    rt = rt.color(Color32::WHITE).background_color(Color32::from_rgb(0xD0, 0x20, 0x20));
                } else if prep && rs.prep_label != "text" {
                    rt = rt.color(if t.mode == Mode::AffPrep { AFF } else { NEG });
                }
                let tip = if up { "Counting up — click to edit when paused" } else { "Click to edit when paused" };
                let r = ui.add(egui::Label::new(rt).sense(egui::Sense::click())).on_hover_text(tip);
                if r.clicked() && !t.running {
                    rs.flash_text = Some(timer::format_ms(t.visible_ms(now), up));
                }
            }
            if let Some((left, verdict, tip)) = &pace {
                ui.horizontal(|ui| {
                    if let Some((_, _, hue)) = verdict {
                        let (rect, _) = ui.allocate_exact_size(egui::vec2(8.0, 8.0), egui::Sense::hover());
                        ui.painter().circle_filled(rect.center(), 3.5, hue_color(*hue));
                    }
                    ui.label(RichText::new(left).small()).on_hover_text(tip);
                });
            }
        });
        if ui.button(if t.running { "⏸" } else { "▶" }).on_hover_text("Start or pause").clicked() {
            rs.timer.toggle(now);
        }
        let n = if rs.show_fourth_preset { 4 } else { 3 };
        for k in 0..n {
            let Some(&m) = rs.speech_presets.get(k) else { continue };
            let label = if m.fract() == 0.0 { format!("{m:.0}") } else { format!("{m}") };
            if ui.button(label).on_hover_text(format!("Load a {m}-minute speech")).clicked() {
                rs.timer.load_preset(m, now);
            }
        }
        for (aff, mode) in [(true, Mode::AffPrep), (false, Mode::NegPrep)] {
            let time = timer::format_ms(t.prep_ms(aff, now), false);
            let text = if rs.prep_label == "color" { time } else { format!("{}{time}", if aff { "A:" } else { "N:" }) };
            let mut rt = RichText::new(text);
            if rs.prep_label != "text" {
                rt = rt.color(if aff { AFF } else { NEG });
            }
            let active = t.mode == mode;
            if ui.selectable_label(active, rt).on_hover_text(if aff { "Affirmative prep" } else { "Negative prep" }).clicked() {
                rs.timer.select(mode, now);
            }
        }
        let (glyph, tip) = if popout { ("Pop in", "Pop timer back into CardMirror") } else { ("Pop out", "Pop timer out into a floating window") };
        if ui.small_button(glyph).on_hover_text(tip).clicked() {
            rs.timer.popped_out = !popout;
            rs.timer.visible = true;
        }
    });
}

/// The Word Count dialog (Σ): every reader's flow and lay time for the
/// document or the selection.
pub fn word_count_window(ctx: &egui::Context, open: &mut bool, e: &Editor, rs: &ReadingSettings) {
    egui::Window::new("Word Count Selection").open(open).collapsible(false).resizable(false).show(ctx, |ui| {
        let sel = e.selection_counts();
        let c = sel.unwrap_or_else(|| e.read_table().whole());
        let cards = cardmirror_core::readtime::count_cards(&e.doc, sel.map(|_| (e.sel.from(), e.sel.to())));
        let card_label = format!("{} {}", format_number(cards), if cards == 1 { "card" } else { "cards" });
        ui.label(format!("{}: {} read-aloud words · {card_label}", if sel.is_some() { "Selection" } else { "Full document" }, format_number(c.total())));
        if rs.readers.is_empty() {
            ui.label("No readers configured. Add some in Settings.");
            return;
        }
        let any_lay = rs.readers.iter().any(Reader::has_lay);
        egui::Grid::new("wc-grid").striped(true).show(ui, |ui| {
            let heads: &[&str] = if any_lay { &["Reader", "Flow WPM", "Flow time", "Lay WPM", "Lay time"] } else { &["Reader", "WPM", "Time"] };
            for h in heads {
                ui.label(RichText::new(*h).strong());
            }
            ui.end_row();
            let rate = |w: f64, t: Option<f64>| match t {
                Some(t) => format!("{w} / {t}"),
                None => format!("{w}"),
            };
            for r in &rs.readers {
                ui.label(&r.name);
                ui.label(rate(r.wpm, r.tag_wpm));
                ui.label(format_time_for(c, r, false));
                if any_lay {
                    ui.label(if r.has_lay() { rate(r.lay_wpm.unwrap(), r.lay_tag_wpm) } else { "—".into() });
                    ui.label(format_time_for(c, r, true));
                }
                ui.end_row();
            }
        });
        let _ = format_secs;
    });
}

/// Settings: readers, the live readouts, and the timer.
pub fn settings_ui(ui: &mut egui::Ui, rs: &mut ReadingSettings) {
    ui.heading("Read times");
    ui.label(RichText::new("Readers for read-time estimates (the first two show in the bottom bar). Blank tag / lay rates mean \"same\" / \"none\".").small());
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
    if ui.small_button("Add reader").clicked() {
        rs.readers.push(Reader::new(&format!("Reader {}", rs.readers.len() + 1), 250.0));
    }
    ui.horizontal(|ui| {
        ui.label("Default read-time speed:");
        ui.selectable_value(&mut rs.default_lay, false, "Flow");
        ui.selectable_value(&mut rs.default_lay, true, "Lay");
    });
    ui.checkbox(&mut rs.live_doc, "Live word count for the whole document");
    ui.checkbox(&mut rs.live_container, "Live read time for the enclosing card / block");
    ui.checkbox(&mut rs.live_remaining, "Live read time for what is left to read");
    ui.checkbox(&mut rs.live_selection, "Live selection word count");
    for (label, v, id) in [("Order of the live word counts while editing", &mut rs.order_edit, "ord-e"), ("… in read mode", &mut rs.order_read, "ord-r")] {
        ui.horizontal(|ui| {
            ui.label(label);
            let cur = ORDERS.iter().find(|o| o.0 == v.as_str()).map_or(ORDERS[0].1, |o| o.1);
            egui::ComboBox::from_id_salt(id).selected_text(cur).show_ui(ui, |ui| {
                for (k, l) in ORDERS {
                    ui.selectable_value(v, k.to_string(), l);
                }
            });
        });
    }
    ui.separator();
    ui.heading("Timer");
    ui.horizontal(|ui| {
        ui.label("Profile:");
        for (id, label) in timer::PROFILES {
            if ui.selectable_label(rs.timer_profile == id, label).clicked() {
                rs.apply_profile(id);
            }
        }
    });
    let id = rs.timer_profile.clone();
    let mut changed = false;
    if let Some(p) = rs.profiles.get_mut(&id) {
        ui.horizontal(|ui| {
            ui.label("Speech presets (min):");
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
    ui.checkbox(&mut rs.show_fourth_preset, "Show a fourth speech preset");
    ui.horizontal(|ui| {
        ui.checkbox(&mut rs.flash, "Flash red at alert points (seconds left):");
        let mut s = rs.flash_secs.iter().map(|x| x.to_string()).collect::<Vec<_>>().join(", ");
        if ui.add_enabled(rs.flash, egui::TextEdit::singleline(&mut s).desired_width(120.0)).changed() {
            rs.flash_secs = s.split([',', ' ']).filter_map(|x| x.trim().parse().ok()).collect();
        }
    });
    ui.horizontal(|ui| {
        ui.checkbox(&mut rs.sound, "Audible timer alerts").on_hover_text("Play a short beep when the running clock crosses each alert point above (the same points the flash uses), and a double beep when time runs out.");
        ui.add_enabled(rs.sound, egui::Slider::new(&mut rs.sound_volume, 0.0..=100.0).text("volume"));
        if ui.add_enabled(rs.sound, egui::Button::new("Test")).clicked() {
            crate::beep::play(crate::beep::Kind::End, rs.sound_volume);
        }
    });
    ui.checkbox(&mut rs.pace_guides, "Show pace guides (the blue reading-position bar and the time left under the timer)");
    ui.checkbox(&mut rs.auto_scroll_with_timer, "Start and pause Auto-Scroll with the timer");
    ui.horizontal(|ui| {
        ui.label("Prep button label style:");
        for (k, l) in [("both", "A: / N: and color"), ("text", "A: / N:"), ("color", "Color")] {
            ui.selectable_value(&mut rs.prep_label, k.to_string(), l);
        }
    });
}

/// The Auto-Scroll speed card: the pace, ◀ / ▶ (Shift for 50), Stop.
pub fn speed_card(ctx: &egui::Context, e: &mut Editor) {
    let Some(a) = e.auto_scroll.as_ref() else { return };
    let (wpm, following) = (a.wpm(), a.following());
    let mut stop = false;
    let mut delta = 0;
    egui::Window::new("Auto-Scroll").collapsible(false).resizable(false).title_bar(true).default_pos([ctx.screen_rect().right() - 220.0, ctx.screen_rect().bottom() - 120.0]).show(ctx, |ui| {
        ui.horizontal(|ui| {
            let step = if ui.input(|i| i.modifiers.shift) { 50 } else { 10 };
            if ui.button("◀").on_hover_text("Slower (Shift: 50 wpm)").clicked() {
                delta = -step;
            }
            ui.label(RichText::new(format!("{wpm} wpm")).strong()).on_hover_text(if following { "Following the blue reading-position bar" } else { "Pacing by the reader's speed" });
            if ui.button("▶").on_hover_text("Faster (Shift: 50 wpm)").clicked() {
                delta = step;
            }
            if ui.button("Stop").clicked() {
                stop = true;
            }
        });
    });
    if delta != 0 {
        e.adjust_auto_scroll(delta);
    }
    if stop {
        e.stop_auto_scroll();
    }
}
