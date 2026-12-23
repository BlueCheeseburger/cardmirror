//! Notices (`status-notices.ts`): errors and other things worth reading again
//! stay behind a chip in the status bar until they are dismissed. Also the
//! notice along the bottom with a button (`showActionToast`).

use super::App;
use crate::chrome::{self, small_button};
use eframe::egui::{self, vec2, Align, Color32, Layout, Rect, RichText, Stroke};

#[derive(Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Debug)]
pub enum Level {
    Info,
    Warning,
    Error,
}

/// What a notice's or a toast's own button does.
#[derive(Clone, PartialEq, Debug)]
pub enum Act {
    /// Save this document somewhere else.
    SaveAs(u64),
    /// Back to the window a document came from, called this.
    Window(u64, String),
}

struct Notice {
    id: u64,
    key: String,
    level: Level,
    title: String,
    body: String,
    count: u32,
    at: String,
    act: Option<(&'static str, Act)>,
    more: bool,
}

#[derive(Default)]
pub struct Notices {
    list: Vec<Notice>,
    next: u64,
    /// The window its list is open in.
    open: Option<u64>,
}

/// The most kept; the oldest go first.
const MAX: usize = 50;
/// A longer message is cut here until Show more.
const CLAMP: usize = 280;

/// How long a message stays up, by its length (`defaultDurationMs`), in seconds.
pub fn read_secs(msg: &str) -> f64 {
    (1.6 + 0.2 * (msg.split_whitespace().count().max(1) - 1) as f64).clamp(1.6, 8.0)
}

impl Notices {
    /// File a notice; true if it is a new one. The same `key` again counts up
    /// and comes to the front.
    fn post(&mut self, level: Level, title: &str, body: &str, key: &str, act: Option<(&'static str, Act)>, at: String) -> bool {
        let old = self.list.iter().position(|n| n.key == key).map(|i| self.list.remove(i));
        let (id, count) = old.as_ref().map_or((self.next, 1), |n| (n.id, n.count + 1));
        self.next += old.is_none() as u64;
        self.list.insert(0, Notice { id, key: key.into(), level, title: title.into(), body: body.into(), count, at, act, more: false });
        self.list.truncate(MAX);
        old.is_none()
    }

    fn worst(&self) -> Option<Level> {
        self.list.iter().map(|n| n.level).max()
    }
}

fn color(level: Level, t: &chrome::Tokens, dark: bool) -> Color32 {
    match (level, dark) {
        (Level::Info, _) => t.text_muted,
        (Level::Warning, false) => Color32::from_rgb(0xca, 0x8a, 0x04),
        (Level::Warning, true) => Color32::from_rgb(0xea, 0xb3, 0x08),
        (Level::Error, false) => Color32::from_rgb(0xb0, 0x00, 0x20),
        (Level::Error, true) => Color32::from_rgb(0xef, 0x44, 0x44),
    }
}

/// A notice along the bottom of a window with one button.
pub struct Toast {
    win: u64,
    msg: String,
    label: &'static str,
    act: Act,
    /// When it goes, once it has been shown.
    until: Option<f64>,
}

impl App {
    /// Say something went wrong, and keep it under the status bar's chip.
    pub(super) fn problem(&mut self, title: &str, body: impl Into<String>) {
        let body = body.into();
        self.notice(Level::Error, title, &body, &format!("{title}\n{body}"), None);
    }

    /// An AI tool failed; the same tool failing again counts up (`aiFailureNotice`).
    pub(super) fn ai_problem(&mut self, tool: &str, e: impl std::fmt::Display) {
        self.notice(Level::Error, &format!("{tool} failed"), &format!("{tool}: {e}"), &format!("ai:{tool}"), None);
    }

    pub(super) fn notice(&mut self, level: Level, title: &str, body: &str, key: &str, act: Option<(&'static str, Act)>) {
        let at = chrono::Local::now().format("%-I:%M %p").to_string();
        if self.notices.post(level, title, body, key, act, at) {
            // Timed from when it is first seen.
            self.status = Some((body.to_string(), f64::INFINITY));
        }
    }

    pub(super) fn action_toast(&mut self, win: u64, msg: String, label: &'static str, act: Act) {
        self.toast = Some(Toast { win, msg, label, act, until: None });
    }

    fn do_act(&mut self, act: Act, ctx: &egui::Context) {
        match act {
            Act::SaveAs(uid) => match self.tab_index(uid) {
                Some(i) => self.request_save(i, true, ctx),
                None => self.say("That document is closed or in another window.", ctx),
            },
            Act::Window(id, label) => {
                if self.others.iter().any(|w| w.id == id) {
                    self.focus_window(id, ctx);
                } else {
                    self.say(format!("{label} has closed."), ctx);
                }
            }
        }
    }

    /// The chip in the status bar (`#notice-chip`), hidden with nothing filed.
    pub(super) fn notice_chip(&mut self, ui: &mut egui::Ui) {
        let Some(worst) = self.notices.worst() else { return };
        let t = chrome::tokens_ui(ui);
        let c = color(worst, &t, ui.visuals().dark_mode);
        let g = ui.painter().layout_no_wrap(self.notices.list.len().to_string(), egui::FontId::new(12.8, if worst == Level::Info { egui::FontFamily::Name(crate::fonts::UI_DIGITS.into()) } else { chrome::bold_family() }), c);
        let (r, resp) = ui.allocate_exact_size(vec2(16.0 + g.size().x, 18.4), egui::Sense::click());
        let at = egui::pos2(r.min.x + 6.0, r.center().y);
        let p = ui.painter();
        if resp.hovered() {
            p.rect_filled(r.expand2(vec2(4.0, 0.0)), 3.0, t.hover);
        }
        let line = Stroke::new(1.2_f32, c);
        if worst == Level::Info {
            p.circle_stroke(at, 5.6, line);
            p.line_segment([at + vec2(0.0, -0.6), at + vec2(0.0, 2.8)], line);
            p.circle_filled(at + vec2(0.0, -2.6), 0.8, c);
        } else {
            p.add(egui::Shape::closed_line(vec![at + vec2(0.0, -5.4), at + vec2(6.0, 4.8), at + vec2(-6.0, 4.8)], line));
            p.line_segment([at + vec2(0.0, -2.0), at + vec2(0.0, 1.4)], line);
            p.circle_filled(at + vec2(0.0, 3.1), 0.8, c);
        }
        p.galley(egui::pos2(r.min.x + 16.0, r.center().y - g.size().y / 2.0), g, c);
        if resp.on_hover_text("Notices \u{2014} click to review").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            self.notices.open = if self.notices.open == Some(self.win_id) { None } else { Some(self.win_id) };
            self.notices_opened = true;
        }
    }

    /// The open list of notices, and the toast with a button.
    pub(super) fn notices_ui(&mut self, ctx: &egui::Context, bar: Rect) {
        self.toast_ui(ctx, bar);
        let fresh = std::mem::take(&mut self.notices_opened);
        if self.notices.open != Some(self.win_id) {
            return;
        }
        if self.notices.list.is_empty() || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, egui::Key::Escape)) {
            self.notices.open = None;
            return;
        }
        let t = chrome::tokens(ctx);
        let dark = ctx.style().visuals.dark_mode;
        let screen = ctx.screen_rect();
        let w = 416.0_f32.min(screen.width() - 16.0);
        let max_h = 384.0_f32.min(screen.height() * 0.6);
        let (mut dismiss, mut all, mut copy, mut act) = (None, false, None, None);
        let list = &mut self.notices.list;
        let shown = egui::Area::new(egui::Id::new("notices")).order(egui::Order::Foreground).pivot(egui::Align2::RIGHT_BOTTOM).fixed_pos(egui::pos2(screen.max.x - 8.0, bar.min.y - 6.0)).constrain(false).show(ctx, |ui| {
            egui::Frame::new().fill(t.bg).stroke(Stroke::new(1.0_f32, t.border_soft)).corner_radius(10).shadow(egui::Shadow { offset: [0, 10], blur: 30, spread: 0, color: Color32::from_black_alpha(89) }).show(ui, |ui| {
                ui.set_width(w - 2.0);
                ui.spacing_mut().item_spacing = vec2(6.4, 0.0);
                egui::Frame::new().inner_margin(egui::Margin::symmetric(12, 8)).show(ui, |ui| {
                    ui.horizontal(|ui| {
                        ui.label(chrome::bold("Notices").size(16.0).color(t.text));
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| all = small_button(ui, "Dismiss all", 13.6, None, 0.0).clicked());
                    });
                });
                let y = ui.cursor().min.y;
                ui.painter().hline(ui.max_rect().x_range(), y, Stroke::new(1.0_f32, t.border_soft));
                egui::ScrollArea::vertical().max_height(max_h - 48.0).show(ui, |ui| {
                    ui.add_space(4.0);
                    for n in list.iter_mut() {
                        ui.add_space(4.0);
                        let row = egui::Frame::new().outer_margin(egui::Margin::symmetric(8, 0)).inner_margin(egui::Margin { left: 17, right: 12, top: 8, bottom: 10 }).show(ui, |ui| {
                            ui.horizontal(|ui| {
                                ui.label(chrome::bold(&n.title).size(14.4).color(t.text));
                                let when = if n.count > 1 { format!("\u{d7}{} \u{b7} {}", n.count, n.at) } else { n.at.clone() };
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| ui.label(RichText::new(when).size(12.5).color(t.text_muted)));
                            });
                            ui.add_space(4.0);
                            let long = !n.more && n.body.chars().count() > CLAMP;
                            let body = if long { n.body.chars().take(CLAMP).collect::<String>() + "\u{2026}" } else { n.body.clone() };
                            ui.add(egui::Label::new(RichText::new(body).size(13.6).color(t.text_muted).line_height(Some(19.0))).wrap());
                            if long && ui.add(egui::Label::new(RichText::new("Show more").size(12.8).color(t.accent)).sense(egui::Sense::click())).on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                                n.more = true;
                            }
                            ui.add_space(6.4);
                            ui.horizontal(|ui| {
                                if let Some((label, a)) = &n.act {
                                    if chrome::primary_button(ui, label, true).clicked() {
                                        act = Some(a.clone());
                                    }
                                }
                                if small_button(ui, "Copy", 13.6, None, 0.0).clicked() {
                                    copy = Some(format!("{}\n{}", n.title, n.body));
                                }
                                if small_button(ui, "Dismiss", 13.6, None, 0.0).clicked() {
                                    dismiss = Some(n.id);
                                }
                            });
                        });
                        let r = row.response.rect.shrink2(vec2(8.0, 0.0));
                        let line = if n.level == Level::Info { t.border_soft } else { color(n.level, &t, dark) };
                        ui.painter().rect_filled(Rect::from_min_size(r.min, vec2(3.0, r.height())), 0.0, line);
                    }
                    ui.add_space(8.0);
                });
            });
        });
        let away = !fresh && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !shown.response.rect.contains(p) && !bar.contains(p)));
        if let Some(text) = copy {
            ctx.copy_text(text);
            self.say("Copied.", ctx);
        }
        if let Some(id) = dismiss {
            self.notices.list.retain(|n| n.id != id);
        }
        if all {
            self.notices.list.clear();
        }
        if all || away || act.is_some() {
            self.notices.open = None;
        }
        if let Some(a) = act {
            self.do_act(a, ctx);
        }
    }

    fn toast_ui(&mut self, ctx: &egui::Context, bar: Rect) {
        let now = ctx.input(|i| i.time);
        let win = self.win_id;
        let Some(toast) = self.toast.as_mut().filter(|t| t.win == win) else { return };
        let until = *toast.until.get_or_insert(now + 8.0);
        if now >= until {
            self.toast = None;
            return;
        }
        ctx.request_repaint_after(std::time::Duration::from_secs_f64(until - now));
        let dark = ctx.style().visuals.dark_mode;
        // Dark on the light theme, the other way round on the dark one's page.
        let (fill, ink) = (Color32::from_black_alpha(if dark { 235 } else { 217 }), Color32::WHITE);
        // Clear of the panes' own footers too.
        let up = if self.settings.workspace { 22.8 } else { 0.0 };
        let (msg, label) = (toast.msg.clone(), toast.label);
        let at = egui::pos2(ctx.screen_rect().center().x, bar.min.y - up - 8.0);
        let hit = egui::Area::new(egui::Id::new("action-toast")).order(egui::Order::Tooltip).pivot(egui::Align2::CENTER_BOTTOM).fixed_pos(at).show(ctx, |ui| {
            egui::Frame::new().fill(fill).stroke(if dark { Stroke::new(1.0_f32, chrome::tokens_ui(ui).border_soft) } else { Stroke::NONE }).corner_radius(4).inner_margin(egui::Margin { left: 13, right: 8, top: 6, bottom: 6 }).show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 12.0;
                    ui.spacing_mut().button_padding = vec2(9.6, 2.4);
                    let g = ui.painter().layout(msg, egui::FontId::proportional(12.48), ink, 416.0);
                    ui.label(g);
                    crate::chrome::fill_btn(ui, true, egui::Button::new(chrome::bold(label).size(12.48).color(ink)).stroke(Stroke::new(1.0_f32, ink.gamma_multiply(0.45))).corner_radius(4), ink.gamma_multiply(0.14)).on_hover_cursor(egui::CursorIcon::PointingHand).clicked()
                })
                .inner
            })
            .inner
        });
        if hit.inner {
            let act = self.toast.take().unwrap().act;
            self.do_act(act, ctx);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_repeated_notice_counts_up_and_comes_first() {
        let mut n = Notices::default();
        let mut post = |level, key: &str, body: &str| n.post(level, "T", body, key, None, "1:00 PM".into());
        assert!(post(Level::Info, "a", "one"));
        assert!(post(Level::Error, "b", "two"));
        assert!(!post(Level::Warning, "a", "three"));
        let got: Vec<(&str, u32, &str)> = n.list.iter().map(|x| (x.key.as_str(), x.count, x.body.as_str())).collect();
        assert_eq!(got, [("a", 2, "three"), ("b", 1, "two")]);
        assert_eq!(n.worst(), Some(Level::Error));
        for i in 0..60 {
            n.post(Level::Info, "T", "x", &i.to_string(), None, String::new());
        }
        assert_eq!(n.list.len(), MAX);
    }

    #[test]
    fn a_message_stays_long_enough_to_read() {
        assert_eq!(read_secs("Saved"), 1.6);
        assert_eq!(read_secs(&"word ".repeat(11)), 3.6);
        assert_eq!(read_secs(&"word ".repeat(200)), 8.0);
    }
}
