//! Clod (`clod.ts`, `clod-configurator.ts`): the persona for the AI
//! "thinking…" indicator, and the dialog that customizes it.

use cardmirror_core::clod as cl;
use eframe::egui;

use super::App;

/// A line of the pool changes this often while a reply is awaited.
const TICK_S: f64 = 4.0;

/// The configurator's edits, applied on Save.
pub struct Draft {
    name: String,
    pronouns: String,
    custom: cl::Pronouns,
    /// One activity per line, per period; empty = the built-in list.
    text: [String; 4],
    ranges: [(u32, u32); 4],
    tab: usize,
}

#[derive(Default)]
pub struct ClodState {
    pub draft: Option<Draft>,
}

impl App {
    /// The name the AI signs its replies with: the persona when Clod mode is on.
    pub fn ai_author_name(&self) -> String {
        let s = &self.settings.ai;
        if s.clod_enabled && !s.persona_name.trim().is_empty() {
            s.persona_name.trim().to_string()
        } else if s.clod_enabled {
            "Clod".into()
        } else {
            "AI".into()
        }
    }

    fn pronouns(&self) -> cl::Pronouns {
        let s = &self.settings.ai;
        if s.pronouns == "custom" { s.custom_pronouns.clone() } else { cl::preset(&s.pronouns) }
    }

    fn ranges(&self) -> cl::Ranges {
        let r = &self.settings.ai.ranges;
        if r.len() == 4 { [r[0], r[1], r[2], r[3]] } else { cl::DEFAULT_RANGES }
    }

    /// The text for a step in flight (`inFlightLine`): the persona's voice, or the plain gerund.
    pub fn in_flight(&self, gerund: &str) -> String {
        let g = gerund.trim_end_matches('\u{2026}').trim_end_matches("...");
        let mut c = g.chars();
        let lower = match c.next() {
            Some(f) => format!("{}{}", f.to_lowercase(), c.as_str()),
            None => String::new(),
        };
        let name = self.ai_author_name();
        cl::in_flight_line(&lower, self.settings.ai.clod_enabled, &name)
    }

    /// The cycling line shown while a model composes a reply: a Clod activity
    /// when Clod mode is on, else "Thinking…".
    pub fn thinking_line(&self, time: f64) -> String {
        if !self.settings.ai.clod_enabled {
            return "Thinking\u{2026}".into();
        }
        use chrono::{Datelike, Timelike};
        let now = chrono::Local::now();
        let pool = cl::activities_for_now(&self.settings.ai.activities, &self.ranges(), now.hour(), now.month(), now.day());
        if pool.is_empty() {
            return "Clod is thinking\u{2026}".into();
        }
        // A different line every few seconds, in a scattered order.
        let tick = (time / TICK_S).floor() as u64;
        let i = (tick.wrapping_mul(2654435761).rotate_left(13) as usize) % pool.len();
        cl::personalize(&pool[i], &self.settings.ai.persona_name, &self.pronouns())
    }

    /// Settings → AI: Clod mode, and the dialog's button.
    pub fn clod_settings_ui(&mut self, ui: &mut egui::Ui) {
        ui.separator();
        ui.checkbox(&mut self.settings.ai.clod_enabled, "Enable Clod mode")
            .on_hover_text("When the AI is composing a reply, the in-flight text cycles through time-of-day Clod activities (\"Clod is making toast\u{2026}\") instead of plain \"Thinking\u{2026}\".");
        if self.settings.ai.clod_enabled && ui.button("Customize Clod\u{2026}").clicked() && self.ai.clod.draft.is_none() {
            let s = &self.settings.ai;
            let name = if s.persona_name.trim().is_empty() { "Clod".to_string() } else { s.persona_name.clone() };
            self.ai.clod.draft = Some(Draft {
                name,
                pronouns: if s.pronouns.is_empty() { "he".into() } else { s.pronouns.clone() },
                custom: s.custom_pronouns.clone(),
                text: [0, 1, 2, 3].map(|i| s.activities[i].join("\n")),
                ranges: self.ranges(),
                tab: 0,
            });
        }
    }

    /// The Customize Clod window.
    pub fn clod_dialog(&mut self, ctx: &egui::Context) {
        let Some(d) = self.ai.clod.draft.as_mut() else { return };
        let mut save = false;
        let mut cancel = false;
        egui::Window::new("Customize Clod").collapsible(false).default_width(480.0).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                for (i, l) in ["Persona", "Morning", "Day", "Evening", "Night", "Time periods"].iter().enumerate() {
                    ui.selectable_value(&mut d.tab, i, *l);
                }
            });
            ui.separator();
            match d.tab {
                0 => {
                    ui.horizontal(|ui| {
                        ui.label("Name");
                        ui.add(egui::TextEdit::singleline(&mut d.name).desired_width(200.0));
                    });
                    ui.label("Pronouns");
                    for (k, l) in [("he", "he / him (his / himself)"), ("she", "she / her (her / herself)"), ("they", "they / them (their / themself)"), ("it", "it / it (its / itself)"), ("custom", "Custom\u{2026}")] {
                        ui.radio_value(&mut d.pronouns, k.to_string(), l);
                    }
                    if d.pronouns == "custom" {
                        for (l, f) in [("Subject (he)", &mut d.custom.subject), ("Object (him)", &mut d.custom.object), ("Possessive (his)", &mut d.custom.possessive), ("Reflexive (himself)", &mut d.custom.reflexive)] {
                            ui.horizontal(|ui| {
                                ui.label(l);
                                ui.add(egui::TextEdit::singleline(f).desired_width(140.0));
                            });
                        }
                    }
                }
                1..=4 => {
                    let p = d.tab - 1;
                    ui.label("One activity per line. Leave it empty to use the built-in list.");
                    ui.add(egui::TextEdit::multiline(&mut d.text[p]).desired_rows(12).desired_width(f32::INFINITY).hint_text("Clod is making toast\u{2026}"));
                    if ui.button("Reset to defaults").clicked() {
                        d.text[p].clear();
                    }
                }
                _ => {
                    ui.label("The hour (0\u{2013}23) each period starts and ends; a period may cross midnight. Holidays replace the day list.");
                    for (i, l) in ["Morning", "Day", "Evening", "Night"].iter().enumerate() {
                        ui.horizontal(|ui| {
                            ui.label(*l);
                            ui.add(egui::DragValue::new(&mut d.ranges[i].0).range(0..=23));
                            ui.label("to");
                            ui.add(egui::DragValue::new(&mut d.ranges[i].1).range(0..=23));
                        });
                    }
                    if ui.button("Reset time periods to defaults").clicked() {
                        d.ranges = cl::DEFAULT_RANGES;
                    }
                }
            }
            ui.separator();
            ui.horizontal(|ui| {
                if ui.button("Save").clicked() {
                    save = true;
                }
                if ui.button("Cancel").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    cancel = true;
                }
            });
        });
        if save {
            let d = self.ai.clod.draft.take().unwrap();
            let s = &mut self.settings.ai;
            s.persona_name = d.name.trim().to_string();
            s.pronouns = d.pronouns;
            s.custom_pronouns = d.custom;
            for i in 0..4 {
                s.activities[i] = d.text[i].lines().map(str::trim).filter(|l| !l.is_empty()).map(str::to_string).collect();
            }
            s.ranges = if d.ranges == cl::DEFAULT_RANGES { Vec::new() } else { d.ranges.to_vec() };
        } else if cancel {
            self.ai.clod.draft = None;
        }
    }
}
