//! Round Mode's questions, history, report and status pill
//! (`round-mode-ui.ts`), and what it notes of co-editing sessions.

use super::App;
use crate::{chrome, round};
use cardmirror_core::round_mode as rm;
use eframe::egui::{self, vec2, Color32, FontId, Stroke};
use std::collections::HashMap;

#[derive(Clone, Copy, PartialEq)]
pub enum Ask {
    Start,
    Stop,
    History,
    Clear,
}

/// A co-editing session open here, as the log knows it.
pub struct Watched {
    log: rm::SessionLog,
    room: String,
    title: String,
    file: String,
    role: &'static str,
}

impl Watched {
    fn with<R>(&mut self, f: impl FnOnce(&mut rm::SessionLog, &rm::Label) -> R) -> R {
        let l = rm::Label { session: &self.room, title: &self.title, file: &self.file, role: self.role };
        f(&mut self.log, &l)
    }
}

#[derive(Default)]
pub struct RoundUi {
    pub ask: Option<Ask>,
    sessions: HashMap<u64, Watched>,
    on: bool,
}

/// How many past rounds the history lists (newest first).
const SHOWN: usize = 15;

fn write(all: impl IntoIterator<Item = serde_json::Map<String, serde_json::Value>>) {
    for e in all {
        round::log(e, None);
    }
}

impl App {
    /// `toggleRoundMode`: ask, then turn it on or off.
    pub(super) fn toggle_round_mode(&mut self) {
        self.round.ask = Some(if round::active() { Ask::Stop } else { Ask::Start });
    }

    /// `exportRoundModeLog`: write the report wherever the user chooses.
    pub(super) fn export_round_log(&mut self, ctx: &egui::Context) {
        let state = round::state();
        let Some(active) = state.active else {
            return self.say("Round Mode is off: there is no log to export.", ctx);
        };
        let text = round::log_text();
        let lines = rm::split_log(&text);
        let verdict = rm::verify(&active, &lines, &round::sha256);
        let ok = verdict.is_ok();
        let contacts: Vec<rm::Contact> = self.settings.contacts.iter().map(|c| rm::Contact { name: c.name.clone(), code: c.code.clone(), rid: crate::pairing::routing_id(&c.code).unwrap_or_default() }).collect();
        let now = round::now();
        let report = rm::Report { active: &active, lines: &lines, verdict, past: &state.past, now, app: &round::info(), contacts: &contacts, offset: &round::offset }.render();
        let Some(path) = rfd::FileDialog::new().add_filter("Text", &["txt"]).set_file_name(rm::report_file_name(now, &round::offset)).save_file() else { return };
        match std::fs::write(&path, report) {
            Ok(()) if ok => self.say("Round Mode report saved", ctx),
            Ok(()) => self.say("Round Mode report saved (the log failed its check; see the report)", ctx),
            Err(e) => self.problem("Couldn't save the Round Mode report", e.to_string()),
        }
    }

    pub(super) fn round_dialog(&mut self, ctx: &egui::Context) {
        let Some(ask) = self.round.ask else { return };
        let state = round::state();
        match ask {
            Ask::Start => {
                let detail = format!(
                    "Until you turn it off:\n\u{2022} {}\n\u{2022} CardMirror keeps a log on this device of edits other people make in co-editing sessions you have open, and of cards you send and receive. The log is never sent anywhere; you can export it yourself.\n\u{2022} The time you turned it on is kept, through restarts and crashes.",
                    rm::AI_LINE
                );
                let Some(pick) = chrome::choice(ctx, "round-start", "Turn on Round Mode?", &detail, None, &["Turn on Round Mode"], 0, "Cancel") else { return };
                self.round.ask = None;
                if pick.is_some() {
                    let m = if round::start() { "Round Mode is on" } else { "Round Mode could not be turned on: this device can't store its record." };
                    self.say(m, ctx);
                }
            }
            Ask::Stop => {
                let Some(a) = &state.active else {
                    self.round.ask = None;
                    return;
                };
                let detail = format!("Round Mode has been {}.\n\nAI features become available again, and the start and end times of this round are kept.", round::on_since(a.started_at));
                let warn = "Turning it off deletes this round's log. It cannot be recovered. Export it first if anyone may ask to see it.";
                match chrome::choice(ctx, "round-stop", "Turn off Round Mode?", &detail, Some(warn), &["Export the log first\u{2026}", "Turn off and delete the log"], 1, "Cancel") {
                    None => {}
                    // Back to the question, with the log exported or not.
                    Some(Some(0)) => self.export_round_log(ctx),
                    Some(p) => {
                        self.round.ask = None;
                        if p.is_some() {
                            round::stop();
                            self.say("Round Mode is off; this round's log was deleted", ctx);
                        }
                    }
                }
            }
            Ask::History => {
                let mut lines = vec![match &state.active {
                    Some(a) => format!("Round Mode is {}. {} log {} so far.", round::on_since(a.started_at), a.count, if a.count == 1 { "record" } else { "records" }),
                    None => "Round Mode is off.".to_string(),
                }];
                lines.push(String::new());
                let past = &state.past;
                if past.is_empty() {
                    lines.push("No past rounds on this device.".into());
                } else {
                    lines.push(format!("Past rounds on this device ({}), newest first:", past.len()));
                    let t = |ms| rm::format_time(ms, &round::offset);
                    lines.extend(past.iter().rev().take(SHOWN).map(|p| format!("\u{2022} {}  to  {}  ({})", t(p.started_at), t(p.ended_at), rm::elapsed(p.ended_at - p.started_at))));
                    if past.len() > SHOWN {
                        lines.push(format!("\u{2026}and {} earlier (all of them are in an exported report).", past.len() - SHOWN));
                    }
                }
                lines.push(String::new());
                lines.push("Only each round's start and end times are kept, on this device. A round's log is deleted when the round ends.".into());
                let mut names = Vec::new();
                if state.active.is_some() {
                    names.extend(["Export the log\u{2026}", "Turn off Round Mode\u{2026}"]);
                }
                if !past.is_empty() {
                    names.push("Clear past rounds");
                }
                let Some(pick) = chrome::choice(ctx, "round-history", "Round Mode History", &lines.join("\n"), None, &names, 0, "Close") else { return };
                self.round.ask = None;
                match pick.map(|i| names[i].chars().next()) {
                    Some(Some('E')) => self.export_round_log(ctx),
                    Some(Some('T')) => self.round.ask = Some(Ask::Stop),
                    Some(Some('C')) => self.round.ask = Some(Ask::Clear),
                    _ => {}
                }
            }
            Ask::Clear => {
                let n = state.past.len();
                let detail = format!("The start and end times of {n} past {} are deleted from this device. This cannot be undone.", if n == 1 { "round" } else { "rounds" });
                let Some(pick) = chrome::choice(ctx, "round-clear", "Clear past rounds?", &detail, None, &["Clear past rounds"], 0, "Cancel") else { return };
                self.round.ask = None;
                if pick.is_some() {
                    round::clear_past();
                    self.say("Past rounds cleared", ctx);
                }
            }
        }
    }

    /// The red pill in the status bar while a round is on.
    pub(super) fn round_pill(&mut self, ui: &mut egui::Ui) {
        if !round::active() {
            return;
        }
        let Some(a) = round::state().active else { return };
        let c = if ui.visuals().dark_mode { Color32::from_rgb(0xff, 0x8a, 0x80) } else { Color32::from_rgb(0xc6, 0x28, 0x28) };
        let text = format!("Round Mode \u{b7} {}", rm::pill_elapsed(round::now() - a.started_at));
        let g = ui.painter().layout_no_wrap(text, FontId::new(11.5, egui::FontFamily::Name(crate::fonts::UI_DIGITS.into())), c);
        let (r, resp) = ui.allocate_exact_size(vec2(g.size().x + 30.6, 19.0), egui::Sense::click());
        let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
        let p = ui.painter();
        p.rect(r, 9.5, c.gamma_multiply(if resp.hovered() { 0.18 } else { 0.11 }), Stroke::new(1.0_f32, c.gamma_multiply(0.55)), egui::StrokeKind::Inside);
        p.circle_filled(egui::pos2(r.min.x + 12.4, r.center().y), 3.6, c);
        p.galley(egui::pos2(r.min.x + 21.6, r.center().y - g.size().y / 2.0), g, c);
        if resp.on_hover_text(format!("Round Mode is {}. Click for Round Mode History.", round::on_since(a.started_at))).clicked() {
            self.round.ask = Some(Ask::History);
        }
        ui.ctx().request_repaint_after(std::time::Duration::from_secs(30));
    }

    /// Who a session's participants say they are.
    pub(super) fn round_declared(&mut self, uid: u64, own: &str, all: &[(String, String)]) {
        if let Some(w) = self.round.sessions.get_mut(&uid) {
            write(w.with(|log, l| log.declarations(l, own, all)));
        }
    }

    /// Partners changed the document in tab `uid`.
    pub(super) fn round_edited(&mut self, uid: u64, peers: &[(String, String)], change: rm::Change, place: String) {
        if let Some(w) = self.round.sessions.get_mut(&uid) {
            write(w.with(|log, l| log.edited(l, peers, change, place, round::now())));
        }
    }

    /// Each frame: sessions that opened or closed, and bursts gone quiet.
    pub(super) fn round_frame(&mut self, ctx: &egui::Context) {
        let on = round::active();
        let changed = std::mem::replace(&mut self.round.on, on) != on;
        let mut live: Vec<(u64, String, String, String, &'static str)> = Vec::new();
        for t in self.all_tabs() {
            if let Some(h) = &t.collab {
                let file = t.path.as_ref().and_then(|p| p.file_name()).map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                live.push((t.uid, h.room.chars().take(8).collect(), t.title.clone(), file, if h.spectator { "spectator" } else if h.host { "host" } else { "participant" }));
            }
        }
        let gone: Vec<u64> = self.round.sessions.iter().filter(|(k, w)| !live.iter().any(|l| l.0 == **k && l.1 == w.room)).map(|(k, _)| *k).collect();
        for k in gone {
            if let Some(mut w) = self.round.sessions.remove(&k) {
                write(w.with(|log, l| log.closed(l)));
            }
        }
        for (uid, room, title, file, role) in live {
            let new = !self.round.sessions.contains_key(&uid);
            let w = self.round.sessions.entry(uid).or_insert_with(|| Watched { log: Default::default(), room, title: String::new(), file: String::new(), role });
            (w.title, w.file, w.role) = (title, file, role);
            if on && (new || changed) {
                write(w.with(|log, l| log.opened(l)));
            } else if !on && changed {
                w.log.round_over();
            }
            write(w.with(|log, l| log.tick(l, round::now())));
            if w.log.waiting() {
                ctx.request_repaint_after(std::time::Duration::from_millis(700));
            }
        }
    }

    /// The app is closing: what waits is written.
    pub(super) fn round_on_exit(&mut self) {
        for w in self.round.sessions.values_mut() {
            write(w.with(|log, l| log.closed(l)));
        }
    }
}
