//! The pills floating over the bottom left of the document (`.pmd-pill-tray`):
//! the dropzone shelf, Send (`send-pill-ui.ts`) and Receive
//! (`receive-pill-ui.ts`), each opening a list above the row.

use cardmirror_core::sharing as sh;
use eframe::egui::{self, pos2, vec2, Color32, FontFamily, Key, Pos2, Rect, Sense, Stroke, StrokeKind};

use super::{inbox::InboxView, sharing::SubjectPrompt};
use super::App;
use crate::chrome::{self, css_job, css_line, css_put, paint_icon, Tokens};
use crate::pairing::{self, Link};

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Pill {
    Dropzone,
    Send,
    Receive,
}

#[derive(Default)]
pub struct Pills {
    open: Option<Pill>,
    /// Where the row of pills was last drawn.
    pub(super) tray: Option<Rect>,
    scroll: f32,
    /// Leaving (or with true, ending) the session, waiting for a yes.
    exit: Option<bool>,
    /// Typing or pasting a share code to join.
    join: Option<String>,
    /// People to invite once the session that was just started has a code: (people, watch only).
    invites: Vec<(u64, Vec<(String, String)>, bool)>,
}

const W: f32 = 420.0;
const PAD: f32 = 5.0;

/// One list row's parts, drawn right to left from `right`.
struct RowUi<'a> {
    ui: &'a egui::Ui,
    p: &'a egui::Painter,
    t: Tokens,
    view: Rect,
}

impl RowUi<'_> {
    fn click(&self, r: Rect, key: impl std::hash::Hash, tip: &str) -> egui::Response {
        self.ui.interact(r.intersect(self.view), self.ui.id().with(key), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip)
    }

    /// A 24 px bordered icon button (`.pmd-send-invite-btn`).
    fn invite(&self, right: &mut f32, mid: f32, icon: &str, tip: &str, key: impl std::hash::Hash) -> bool {
        let r = Rect::from_min_size(pos2(*right - 24.0, mid - 12.0), vec2(24.0, 24.0));
        let resp = self.click(r, key, tip);
        let on = resp.hovered();
        self.p.rect(r, 6.0, if on { self.t.hover } else { self.t.bg }, Stroke::new(1.0_f32, if on { self.t.accent } else { self.t.border_soft }), StrokeKind::Inside);
        paint_icon(self.ui, r.center(), 15.0, icon, self.t.accent);
        *right = r.min.x - 8.4;
        resp.clicked()
    }

    /// A bare 21 px icon (`.pmd-receive-row-archive` / `-trash`).
    fn bare(&self, right: &mut f32, top: f32, icon: &str, tip: &str, danger: bool, key: impl std::hash::Hash) -> bool {
        let r = Rect::from_min_size(pos2(*right - 21.0, top + 1.0), vec2(21.0, 19.0));
        let resp = self.click(r, key, tip);
        if resp.hovered() {
            self.p.rect_filled(r, 4.0, self.t.hover);
        }
        let col = match (resp.hovered(), danger) {
            (true, true) => Color32::from_rgb(0xC0, 0x39, 0x2B),
            (true, false) => self.t.text,
            _ => self.t.text_muted,
        };
        paint_icon(self.ui, r.center(), 15.0, icon, col);
        *right = r.min.x - 6.4;
        resp.clicked()
    }

    /// An accent-bordered word (`.pmd-receive-row-join`).
    fn word(&self, right: &mut f32, top: f32, text: &str, tip: &str, key: impl std::hash::Hash) -> bool {
        let w = self.p.layout_job(css_job(text, 11.52, chrome::bold_family(), self.t.accent, 0.0, f32::INFINITY)).size().x + 18.0;
        let r = Rect::from_min_size(pos2(*right - w, top), vec2(w, 18.0));
        let resp = self.click(r, key, tip);
        let (fill, col) = if resp.hovered() { (self.t.accent, self.t.bg) } else { (Color32::TRANSPARENT, self.t.accent) };
        self.p.rect(r, 4.0, fill, Stroke::new(1.0_f32, self.t.accent), StrokeKind::Inside);
        let g = self.p.layout_job(css_job(text, 11.52, chrome::bold_family(), col, 0.0, f32::INFINITY));
        css_put(self.p, pos2(r.min.x + 9.0, r.center().y - 6.5), g, 11.52);
        *right = r.min.x - 6.4;
        resp.clicked()
    }

    /// A dashed button of the bottom row (`.pmd-send-action`).
    fn action(&self, r: Rect, icon: &str, text: &str, tip: &str, danger: bool, key: impl std::hash::Hash) -> bool {
        let resp = self.ui.interact(r, self.ui.id().with(key), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text(tip);
        let hot = if danger { Color32::from_rgb(0xC0, 0x39, 0x2B) } else { self.t.accent };
        let (col, line) = if resp.hovered() { (hot, hot) } else { (self.t.text_secondary, self.t.border_soft) };
        if resp.hovered() {
            self.p.rect_filled(r, 6.0, hot.gamma_multiply(0.1));
        }
        let b = r.shrink(0.5);
        let mut pts = Vec::new();
        for (c, from) in [(b.left_top() + vec2(6.0, 6.0), 180.0_f32), (b.right_top() + vec2(-6.0, 6.0), 270.0), (b.right_bottom() - vec2(6.0, 6.0), 0.0), (b.left_bottom() + vec2(6.0, -6.0), 90.0)] {
            pts.extend((0..=4).map(|k| c + 6.0 * egui::Vec2::angled((from + 22.5 * k as f32).to_radians())));
        }
        pts.push(pts[0]);
        self.p.extend(egui::Shape::dashed_line(&pts, Stroke::new(1.0_f32, line), 3.0, 2.0));
        if text.is_empty() {
            paint_icon(self.ui, r.center(), 15.0, icon, col);
        } else {
            let g = self.p.layout_job(css_job(text, 12.48, FontFamily::Proportional, col, 0.0, (r.width() - 33.0).max(10.0)));
            let w = 15.0 + 6.0 + g.size().x;
            let x = r.center().x - w / 2.0;
            paint_icon(self.ui, pos2(x + 7.5, r.center().y), 15.0, icon, col);
            css_put(self.p, pos2(x + 21.0, r.center().y - 7.5), g, 12.48);
        }
        resp.clicked()
    }

    /// A row's three-letter type chip (`.pmd-dropzone-row-type`); its right edge.
    fn chip(&self, at: Pos2, text: &str) -> f32 {
        let dark = self.ui.visuals().dark_mode;
        let c = |r, g, b| Color32::from_rgb(r, g, b);
        let (bg, fg) = match (text, dark) {
            ("TAG" | "UND", false) => (c(214, 142, 36).gamma_multiply(0.18), c(0x8A, 0x5A, 0x14)),
            ("TAG" | "UND", true) => (c(245, 158, 11).gamma_multiply(0.22), c(0xF5, 0xC6, 0x6B)),
            ("ANL", false) => (c(214, 142, 36).gamma_multiply(0.18), c(0x1F, 0x38, 0x64)),
            ("ANL", true) => (c(245, 158, 11).gamma_multiply(0.22), c(0x8A, 0xA9, 0xD1)),
            _ => (self.t.bg_soft, self.t.text_muted),
        };
        let g = self.p.layout_job(css_job(text, 9.92, chrome::heavy_family(), fg, 0.4, f32::INFINITY));
        let w = (g.size().x + 11.2).max(31.7);
        let r = Rect::from_min_size(pos2(at.x, at.y + 1.0), vec2(w, 13.6));
        self.p.rect_filled(r, 6.0, bg);
        css_put(self.p, pos2(r.center().x - g.size().x / 2.0, r.min.y + 1.3), g, 9.92);
        r.max.x
    }
}

/// "3m ago" (`relTime`).
pub fn rel_time(ms: u64) -> String {
    let sec = ((crate::reading::now_ms() - ms as i64) as f64 / 1000.0).max(0.0).round();
    let (min, hr, day) = ((sec / 60.0).round(), ((sec / 60.0).round() / 60.0).round(), (((sec / 60.0).round() / 60.0).round() / 24.0).round());
    if sec < 45.0 {
        "just now".into()
    } else if min < 60.0 {
        format!("{min}m ago")
    } else if hr < 24.0 {
        format!("{hr}h ago")
    } else {
        format!("{day}d ago")
    }
}

impl App {
    /// Draw the tray over the bottom left of `area` (the documents).
    pub(super) fn pills(&mut self, ctx: &egui::Context, area: Rect) {
        self.send_waiting_invites(ctx);
        self.pills.tray = None;
        let sharing = self.settings.pairing_enabled;
        let shelf = self.settings.show_dropzone;
        if !sharing && !shelf {
            return;
        }
        let t = chrome::tokens(ctx);
        let dark = ctx.style().visuals.dark_mode;
        // Dragging a section out of the outline opens Send: drop it on someone.
        let lifted = self.section_drag().is_some();
        let dragging = sharing && self.section_drag().is_some_and(|d| !d.from_shelf());
        if std::mem::take(&mut self.sharing.send_open) {
            self.pills.open = Some(Pill::Send);
        }
        if std::mem::take(&mut self.sharing.receive_open) {
            self.pills.open = Some(Pill::Receive);
        }
        if std::mem::take(&mut self.dropzone.open) {
            self.pills.open = if self.pills.open == Some(Pill::Dropzone) { None } else { Some(Pill::Dropzone) };
        }
        let open = if dragging { Some(Pill::Send) } else { self.pills.open };
        let soft = if dark { Color32::from_rgb(0x1F, 0x1F, 0x1F) } else { Color32::from_rgb(0xFA, 0xFA, 0xFA) };
        let shade = |y: i8, blur: u8, r: Rect, radius: f32| egui::Shadow { offset: [0, y], blur, spread: 0, color: Color32::from_black_alpha(if dark { 90 } else { 26 }) }.as_shape(r, radius);
        let win = self.win_id;
        let row_top = area.max.y - 8.0 - 30.0;
        let left = area.min.x + 8.0;
        let now = ctx.input(|i| i.time);

        let mut toggled = None;
        let row = egui::Area::new(egui::Id::new(("pill-tray", win))).order(egui::Order::Middle).fixed_pos(pos2(left, row_top)).constrain(false).fade_in(false).show(ctx, |ui| {
            let p = ui.painter().clone();
            let mut x = left;
            let total = self.sharing.inbox.iter().filter(|i| !i.archived && !self.is_blocked(i)).count();
            let new = self.unread();
            let kinds = [(shelf, Pill::Dropzone), (sharing, Pill::Send), (sharing, Pill::Receive)];
            for (_, kind) in kinds.into_iter().filter(|k| k.0) {
                let on = open == Some(kind);
                let (icon, label) = match kind {
                    Pill::Dropzone => ("archive", ""),
                    Pill::Send => ("upload", "Send"),
                    Pill::Receive => ("download", "Receive"),
                };
                let badge = match kind {
                    Pill::Receive if new > 0 => Some((format!("{total} \u{b7} {new} new"), true)),
                    Pill::Receive => Some((total.to_string(), false)),
                    Pill::Dropzone if !self.dropzone.items.is_empty() => Some((self.dropzone.items.len().to_string(), false)),
                    _ => None,
                };
                let lg = (!label.is_empty()).then(|| p.layout_job(css_job(label, 12.8, FontFamily::Name(crate::fonts::UI_MEDIUM.into()), Color32::PLACEHOLDER, 0.0, 200.0)));
                let bg = badge.map(|(b, hot)| (p.layout_job(css_job(&b, 11.52, chrome::bold_family(), Color32::PLACEHOLDER, 0.0, 200.0)), hot));
                let w = 2.0 + 17.6 + 16.0 + lg.as_ref().map_or(0.0, |g| 5.6 + g.size().x) + bg.as_ref().map_or(0.0, |(g, _)| 5.6 + (g.size().x + 11.52).max(12.67));
                let r = Rect::from_min_size(pos2(x, row_top), vec2(w, 30.0));
                let tip = match kind {
                    Pill::Dropzone => "The shelf of parked cards".to_string(),
                    Pill::Send => "Drag a card here to send it \u{b7} Click for contacts and collaboration".to_string(),
                    Pill::Receive => match &self.sharing.link {
                        Link::Off => "Card sharing is off: set the relay in Settings \u{2192} Collaboration".into(),
                        Link::Connecting => "Connecting to the relay\u{2026}".into(),
                        Link::Error(e) => format!("Not connected: {e}"),
                        _ => "Cards other people sent you".into(),
                    },
                };
                let resp = ui.interact(r, egui::Id::new(("pill", win, label)), Sense::click()).on_hover_cursor(egui::CursorIcon::PointingHand);
                let resp = if on { resp } else { resp.on_hover_text(tip) };
                p.add(shade(2, 6, r, 6.0));
                let lit = kind == Pill::Receive && now < self.sharing.flash_until;
                if lit {
                    let k = ((self.sharing.flash_until - now) / 0.7) as f32;
                    p.rect_stroke(r, 6.0, Stroke::new(3.0 * k, t.accent.gamma_multiply(k)), StrokeKind::Outside);
                    ctx.request_repaint();
                }
                // A section over the shelf's pill (`.pmd-dropzone-root-drop-target`).
                let take = lifted && kind == Pill::Dropzone && self.section_drag().is_some_and(|d| d.over_shelf(ctx, r));
                let (drop, _, glow) = crate::editor::sections::drop_colors(dark);
                if take {
                    p.rect_stroke(r, 6.0, Stroke::new(2.0_f32, glow), StrokeKind::Outside);
                }
                let hot = on || lit || (resp.hovered() && kind != Pill::Dropzone);
                p.rect(r, 6.0, if resp.hovered() && kind != Pill::Receive { t.hover } else { soft }, Stroke::new(1.0_f32, if take { drop } else if hot { t.accent } else { t.border_soft }), StrokeKind::Inside);
                let col = if on || (resp.hovered() && kind == Pill::Send) { t.text } else { t.text_muted };
                let mut cx = x + 9.8;
                paint_icon(ui, pos2(cx + 8.0, r.center().y), 16.0, icon, if take { drop } else { t.text_muted });
                cx += 16.0 + 5.6;
                if let Some(g) = lg {
                    let gw = g.size().x;
                    let base = g.rows[0].pos.y + g.rows[0].glyphs[0].pos.y;
                    p.galley_with_override_text_color(pos2(cx, r.min.y + 7.5 + css_line(12.8).1 - base), g, col);
                    cx += gw + 5.6;
                }
                if let Some((g, hot)) = bg {
                    let bw = (g.size().x + 11.52).max(12.67);
                    let b = Rect::from_min_size(pos2(cx, r.center().y - 6.5), vec2(bw, 13.0));
                    p.rect_filled(b, 6.5, if hot { t.accent } else { t.hover });
                    let base = g.rows[0].pos.y + g.rows[0].glyphs[0].pos.y;
                    p.galley_with_override_text_color(pos2(b.center().x - g.size().x / 2.0, b.min.y + 11.0 - base), g, if hot { Color32::WHITE } else { t.text_muted });
                }
                if resp.clicked() {
                    toggled = Some(kind);
                }
                x += w + 6.0;
            }
            // The area's size: clicks on it are its own, not the document's.
            let all = Rect::from_min_max(pos2(left, row_top), pos2(x - 6.0, row_top + 30.0));
            ui.allocate_rect(all, Sense::hover());
            all
        });
        self.pills.tray = Some(row.inner);
        if let Some(k) = toggled {
            self.pills.open = if self.pills.open == Some(k) { None } else { Some(k) };
            self.pills.scroll = 0.0;
            self.sharing.flash_repeat = false;
            // Opening Receive is seeing what arrived.
            if self.pills.open == Some(Pill::Receive) && self.unread() > 0 {
                self.sharing.inbox.iter_mut().filter(|i| !i.archived).for_each(|i| i.read = true);
                pairing::save_inbox(&self.sharing.inbox);
            }
            return;
        }
        // "Keep flashing": again every 10 s until opened or nothing is new.
        if self.sharing.flash_repeat {
            if self.unread() == 0 || open == Some(Pill::Receive) || self.settings.receive_flash != "repeat" {
                self.sharing.flash_repeat = false;
            } else if now - self.sharing.last_pulse >= 10.0 {
                self.sharing.last_pulse = now;
                self.sharing.flash_until = now + 0.7;
            }
            ctx.request_repaint_after(std::time::Duration::from_secs(1));
        }
        let Some(open) = open else { return };
        let bottom = row_top - 8.0;
        let max = Rect::from_min_max(pos2(left, area.min.y + 4.0), pos2((left + W).min(area.max.x - 8.0), bottom));
        let popup = match open {
            Pill::Dropzone => self.dropzone_list(ctx, max),
            Pill::Send => self.send_list(ctx, max, dragging),
            Pill::Receive => self.receive_list(ctx, max),
        };
        if open == Pill::Dropzone {
            if let Some(d) = self.section_drag() {
                d.over_shelf(ctx, popup);
            }
        }
        let away = ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !popup.contains(p) && !row.inner.contains(p)));
        if (away && open != Pill::Dropzone && !dragging) || (self.pills.open.is_some() && ctx.input(|i| i.key_pressed(Key::Escape))) {
            self.pills.open = None;
        }
    }

    /// The card a list is drawn on: `heights` of its scrolling part and of the
    /// fixed row under it. Calls `draw` with the scrolled top and the fixed row.
    fn pill_card(&mut self, ctx: &egui::Context, max: Rect, list_h: f32, foot_h: f32, draw: impl FnOnce(&mut Self, &RowUi, Rect, Pos2)) -> Rect {
        let t = chrome::tokens(ctx);
        let dark = ctx.style().visuals.dark_mode;
        let h = (list_h + foot_h + 2.0 * PAD).min(340.0).min(ctx.screen_rect().height() * 0.6).min(max.height());
        let r = Rect::from_min_max(pos2(max.min.x, max.max.y - h), max.max);
        egui::Area::new(egui::Id::new(("pill-popup", self.win_id))).order(egui::Order::Foreground).fixed_pos(r.min).constrain(false).fade_in(false).show(ctx, |ui| {
            let p = ui.painter().clone();
            ui.allocate_rect(r, Sense::click());
            p.add(egui::Shadow { offset: [0, 6], blur: 18, spread: 0, color: Color32::from_black_alpha(if dark { 90 } else { 26 }) }.as_shape(r, 10.0));
            p.rect(r, 10.0, t.bg, Stroke::new(1.0_f32, t.border), StrokeKind::Inside);
            let view = Rect::from_min_max(r.min + vec2(PAD, PAD), pos2(r.max.x - PAD, r.max.y - PAD - foot_h));
            let over = (list_h - view.height()).max(0.0);
            if ui.rect_contains_pointer(r) {
                self.pills.scroll -= ctx.input(|i| i.smooth_scroll_delta.y);
            }
            self.pills.scroll = self.pills.scroll.clamp(0.0, over);
            let clip = p.with_clip_rect(view);
            if over > 1.0 {
                let th = (view.height() * view.height() / list_h).max(24.0);
                let y = view.min.y + (view.height() - th) * self.pills.scroll / over;
                p.rect_filled(Rect::from_min_size(pos2(r.max.x - 5.0, y), vec2(3.5, th)), 2.0, Color32::from_gray(if dark { 110 } else { 175 }));
            }
            if foot_h > 0.0 {
                p.rect_filled(Rect::from_min_size(pos2(view.min.x, view.max.y + 4.0), vec2(view.width(), 1.0)), 0.0, t.border_soft);
            }
            let rows = RowUi { ui, p: &clip, t, view };
            let top = Rect::from_min_size(view.min - vec2(0.0, self.pills.scroll), vec2(view.width(), list_h));
            draw(self, &rows, top, pos2(view.min.x, view.max.y + 9.0));
        });
        r
    }

    fn send_list(&mut self, ctx: &egui::Context, max: Rect, dragging: bool) -> Rect {
        let pairs = self.contact_pairs();
        let groups: Vec<(bool, sh::Target)> = self.settings.groups.iter().map(|g| (self.settings.starred_group.as_deref() == Some(g.id.as_str()), sh::group_target(g, &pairs))).filter(|(_, t)| !t.recipients.is_empty()).collect();
        let people: Vec<(bool, sh::Target)> = self
            .settings
            .contacts
            .iter()
            .filter(|c| !c.hidden)
            .map(|c| (c.starred && self.settings.starred_group.is_none(), sh::Target { recipients: vec![(c.name.clone(), c.code.clone())], label: c.name.clone(), via: None }))
            .collect();
        let name = self.tabs[self.active].title.clone();
        let none = groups.is_empty() && people.is_empty();
        const ROW: f32 = 36.8;
        const HEAD: f32 = 20.2;
        // The heading wraps when the file's name is long.
        let heading = {
            let mut j = egui::text::LayoutJob::default();
            let t = chrome::tokens(ctx);
            let text = if dragging { "Drop the section on someone to send it:".to_string() } else if name.is_empty() { "Send to:".into() } else { format!("Send {name} to:") };
            j.append(&text, 0.0, egui::TextFormat { font_id: egui::FontId::new(10.88, chrome::bold_family()), color: t.text_muted, line_height: Some(13.0), ..Default::default() });
            j.wrap.max_width = max.width() - 2.0 * PAD - 12.8;
            j.wrap.break_anywhere = true;
            ctx.fonts(|f| f.layout_job(j))
        };
        let head_h = heading.rows.len() as f32 * 13.0 + 7.2;
        let list_h = if none { 30.0 } else { 0.0 } + if groups.is_empty() { 0.0 } else { HEAD + ROW * groups.len() as f32 } + if people.is_empty() { 0.0 } else { head_h + ROW * people.len() as f32 };
        let collab = self.tabs[self.active].collab.as_ref().map(|h| (h.host, h.spectator));
        let foot_h = if collab.is_some() && !dragging { 5.0 + 4.0 + 58.0 } else { 36.0 };
        let mut close = false;
        let mut send: Option<(sh::Target, bool, bool)> = None;
        let let_go = dragging && ctx.input(|i| i.pointer.any_released());
        let mut invite: Option<(sh::Target, bool)> = None;
        let mut timer: Option<sh::Target> = None;
        let mut run: Option<&'static str> = None;
        let r = self.pill_card(ctx, max, list_h, foot_h, |app, u, list, foot| {
            let t = u.t;
            let mut y = list.min.y;
            if none {
                css_put(u.p, pos2(list.min.x + 8.0, y + 8.0), u.p.layout_job(css_job("Add a recipient in Settings \u{2192} Collaboration.", 12.16, FontFamily::Proportional, t.text_muted, 0.0, list.width() - 16.0)), 12.16);
            }
            for (title, rows) in [(true, &groups), (false, &people)] {
                if rows.is_empty() {
                    continue;
                }
                if title {
                    css_put(u.p, pos2(list.min.x + 6.4, y + 4.8), u.p.layout_job(css_job("GROUPS", 10.88, chrome::bold_family(), t.text_muted, 0.435, 300.0)), 10.88);
                    y += HEAD;
                } else {
                    u.p.galley(pos2(list.min.x + 6.4, y + 4.8), heading.clone(), t.text_muted);
                    y += head_h;
                }
                for (k, (starred, target)) in rows.iter().enumerate() {
                    let r = Rect::from_min_size(pos2(list.min.x, y), vec2(list.width(), ROW));
                    y += ROW;
                    let mut right = r.max.x - 7.2;
                    let mid = r.center().y;
                    if dragging {
                        // The pencil: drop there to add a subject first.
                        let pen = Rect::from_min_max(pos2(r.max.x - 30.0, r.min.y + 2.0), pos2(r.max.x - 4.0, r.max.y - 2.0));
                        let ptr = ctx.input(|i| i.pointer.interact_pos());
                        let on_pen = ptr.is_some_and(|p| pen.contains(p));
                        let over = ptr.is_some_and(|p| r.intersect(u.view).contains(p));
                        if over && !on_pen {
                            u.p.rect(r, 6.0, t.accent.gamma_multiply(0.15), Stroke::new(2.0_f32, t.accent), StrokeKind::Inside);
                        }
                        u.p.rect(pen, 5.0, if on_pen { t.accent } else { Color32::TRANSPARENT }, Stroke::new(1.0_f32, if on_pen { t.accent } else { t.border_soft }), StrokeKind::Inside);
                        paint_icon(u.ui, pen.center(), 14.0, "edit", if on_pen { Color32::WHITE } else { t.text_muted });
                        if over && let_go {
                            send = Some((target.clone(), true, on_pen));
                        }
                        right = pen.min.x - 6.4;
                    } else {
                        if u.invite(&mut right, mid, "line-timer", "Share your timer", ("timer", title, k)) {
                            timer = Some(target.clone());
                        }
                        if u.invite(&mut right, mid, "line-eye", "Invite to spectate", ("view", title, k)) {
                            invite = Some((target.clone(), true));
                        }
                        if !collab.is_some_and(|c| c.1) && u.invite(&mut right, mid, "line-people", "Invite to collaborate", ("edit", title, k)) {
                            invite = Some((target.clone(), false));
                        }
                    }
                    if title {
                        let g = u.p.layout_job(css_job(&target.recipients.len().to_string(), 11.2, FontFamily::Proportional, t.text_muted, 0.0, 40.0));
                        let w = (g.size().x + 7.84).max(14.4);
                        let b = Rect::from_min_size(pos2(right + 2.0 - w, mid - 6.5), vec2(w, 13.0));
                        u.p.rect_filled(b, 6.5, t.hover);
                        css_put(u.p, pos2(b.center().x - g.size().x / 2.0, b.min.y), g, 11.2);
                        right = b.min.x - 6.4;
                    }
                    let label = format!("{}{}", if *starred { "\u{2605} " } else { "" }, target.label);
                    let fam = if title { FontFamily::Name(crate::fonts::UI_MEDIUM.into()) } else { FontFamily::Proportional };
                    css_put(u.p, pos2(r.min.x + 7.2, mid - 8.0), u.p.layout_job(css_job(&label, 13.12, fam, t.text, 0.0, right - r.min.x - 7.2)), 13.12);
                    if !dragging {
                        let nr = Rect::from_min_max(r.min, pos2(right, r.max.y));
                        let resp = u.click(nr, ("name", title, k), "Click to send the card at the cursor \u{b7} Right-click to add a subject");
                        if resp.clicked() {
                            send = Some((target.clone(), false, false));
                        }
                        if resp.secondary_clicked() {
                            send = Some((target.clone(), false, true));
                        }
                    }
                }
            }
            // The row of buttons.
            let full = list.width();
            let p = u.ui.painter();
            let f = RowUi { ui: u.ui, p, t, view: u.view };
            let cell = |x: f32, y: f32, w: f32| Rect::from_min_size(foot + vec2(x, y), vec2(w, 27.0));
            if dragging {
                if f.action(cell(0.0, 0.0, full), "line-person-add", "Send custom", "Drop on a recipient, or press to pick several", false, "custom") {
                    run = Some("custom");
                }
                return;
            }
            match collab {
                None => {
                    let w = full - 34.0;
                    let a = (w * 0.5189).round();
                    if f.action(cell(0.0, 0.0, a), "line-person-add", "Add contact", "Add a contact by pairing code", false, "add") {
                        run = Some("contacts");
                    }
                    if f.action(cell(a + 4.0, 0.0, w - a - 4.0), "line-people", "Start session", "Start a collaboration session on this document", false, "start") {
                        run = Some("start");
                    }
                    if f.action(cell(full - 30.0, 0.0, 30.0), "settings", "", "Collaboration settings", false, "gear") {
                        run = Some("settings");
                    }
                }
                Some((host, watching)) => {
                    let w = (full - 2.0 * 34.0 - 4.0) / 2.0;
                    let all = [("line-people", "Copy edit code", "Copy this session\u{2019}s edit code for a teammate to join and co-edit", "collabCopyShareCode"), ("line-link", "Copy edit link", "Copy this session\u{2019}s invite link (co-editing)", "collabCopyInviteLink"), ("line-eye", "Copy view code", "Copy this session\u{2019}s view code (watch only, no editing)", "collabCopyViewCode"), ("line-link", "Copy view link", "Copy this session\u{2019}s view link (watch only, no editing)", "collabCopyViewLink")];
                    for (i, (icon, label, tip, id)) in all.into_iter().filter(|a| !watching || a.3.contains("View")).enumerate() {
                        if f.action(cell((i % 2) as f32 * (w + 4.0), (i / 2) as f32 * 31.0, w), icon, label, tip, false, id) {
                            run = Some(id);
                        }
                    }
                    let x = 2.0 * (w + 4.0);
                    let tall = |x: f32| Rect::from_min_size(foot + vec2(x, 0.0), vec2(30.0, 58.0));
                    let leave = if host { "Leave the session (it keeps running for the others)" } else if watching { "Stop watching this session" } else { "Leave the session" };
                    if f.action(if host { cell(x, 0.0, 30.0) } else { tall(x) }, "line-leave", "", leave, false, "leave") {
                        run = Some("leave");
                    }
                    if host && f.action(cell(x, 31.0, 30.0), "line-end", "", "End the session for everyone", true, "end") {
                        run = Some("end");
                    }
                    if f.action(cell(x + 34.0, 0.0, 30.0), "settings", "", "Collaboration settings", false, "gear") {
                        run = Some("settings");
                    }
                    if f.action(cell(x + 34.0, 31.0, 30.0), "line-person-add", "", "Add a contact by pairing code", false, "add") {
                        run = Some("contacts");
                    }
                }
            }
            let _ = app;
        });
        if let Some((to, src, subject)) = send {
            close = true;
            let clip = src.then(|| self.section_drag_clip()).flatten().filter(|c| !c.paras.is_empty());
            if src {
                self.sdrag = None;
            }
            match (clip, subject) {
                (Some(c), false) => self.send_sections(&c.paras, to, ctx),
                (None, false) => self.send_card_via(to.recipients, Some(to.label), to.via, "", ctx),
                // A subject first; it goes with what was dropped, or the card at the cursor.
                (c, true) => self.sharing.subject = Some(SubjectPrompt::to(to.recipients, Some(to.label), to.via).of(c.map(|c| c.paras))),
            }
        }
        if let Some((to, view)) = invite {
            close = true;
            self.invite_or_start(to.recipients, view, ctx);
        }
        if let Some(to) = timer {
            close = true;
            self.share_timer(to.recipients, to.label, to.via, ctx);
        }
        if let Some(id) = run {
            close = true;
            match id {
                "custom" => self.sharing.subject = Some(SubjectPrompt::custom(self.settings.contacts.len())),
                "contacts" | "settings" => {
                    self.show_settings = true;
                    self.settings_jump = Some("Collaboration");
                }
                "start" => self.start_session(ctx),
                "leave" => self.pills.exit = Some(false),
                "end" => self.pills.exit = Some(true),
                id => self.exec(id, ctx),
            }
        }
        if close {
            self.pills.open = None;
        }
        r
    }

    /// Invite people to this document's session, starting one if it has none.
    fn invite_or_start(&mut self, to: Vec<(String, String)>, view: bool, ctx: &egui::Context) {
        if self.tabs[self.active].collab.is_none() {
            self.start_session(ctx);
            self.collab_share_open = false;
            if self.tabs[self.active].collab.is_none() {
                return;
            }
        }
        self.pills.invites.push((self.tabs[self.active].uid, to, view));
    }

    fn send_waiting_invites(&mut self, ctx: &egui::Context) {
        let mut later = Vec::new();
        for (uid, to, view) in std::mem::take(&mut self.pills.invites) {
            let Some(tab) = self.tabs.iter().position(|t| t.uid == uid) else { continue };
            match &self.tabs[tab].collab {
                Some(h) if h.share_code.is_empty() => later.push((uid, to, view)),
                Some(_) => {
                    let was = std::mem::replace(&mut self.active, tab);
                    self.invite_to(to, view, ctx);
                    self.active = was;
                }
                None => {}
            }
        }
        self.pills.invites = later;
    }

    fn receive_list(&mut self, ctx: &egui::Context, max: Rect) -> Rect {
        let mut items: Vec<pairing::InboxItem> = self.sharing.inbox.iter().filter(|i| !i.archived && !self.is_blocked(i)).cloned().collect();
        items.sort_by(|a, b| b.received_at.cmp(&a.received_at));
        let height = |i: &pairing::InboxItem| 12.8 + 16.0 + 1.6 + 13.0 + if i.subject.as_deref().is_some_and(|s| !s.trim().is_empty()) { 18.0 } else { 0.0 };
        let list_h: f32 = if items.is_empty() { 35.0 } else { items.iter().map(height).sum() };
        enum Do {
            Insert(String, bool),
            Preview(String),
            Archive(String),
            Delete(String),
            Join(String),
            Timer(String),
        }
        let mut act = None;
        let mut run = None;
        let labels: Vec<String> = items.iter().map(|i| self.sender_label(i)).collect();
        let r = self.pill_card(ctx, max, list_h, 36.0, |_, u, list, foot| {
            let t = u.t;
            let mut y = list.min.y;
            if items.is_empty() {
                css_put(u.p, pos2(list.min.x + 8.0, y + 9.6), u.p.layout_job(css_job("You haven't received anything yet.", 12.48, FontFamily::Proportional, t.text_muted, 0.0, list.width() - 16.0)), 12.48);
            }
            for (it, from) in items.iter().zip(&labels) {
                let h = height(it);
                let r = Rect::from_min_size(pos2(list.min.x, y), vec2(list.width(), h));
                y += h;
                if !r.intersects(u.view) {
                    continue;
                }
                let over = u.ui.rect_contains_pointer(r.intersect(u.view));
                if over || !it.read {
                    u.p.rect_filled(r, 6.0, if over { t.hover } else { t.accent_soft });
                }
                let invite = it.invite_code();
                let timer = crate::sharedtimer::parse_invite(&it.item_type, &it.slice_json);
                let top = r.min.y + 6.4;
                let mut right = r.max.x - 7.2;
                if u.bare(&mut right, top, "trash", "Delete", true, ("del", &it.id)) {
                    act = Some(Do::Delete(it.id.clone()));
                }
                if u.bare(&mut right, top, "archive", "Archive: keep it, out of your inbox", false, ("arc", &it.id)) {
                    act = Some(Do::Archive(it.id.clone()));
                }
                let label = if let Some(i) = &timer {
                    if u.word(&mut right, top, "Join", "Join the shared timer: your timer follows theirs until you leave", ("join", &it.id)) {
                        act = Some(Do::Timer(it.id.clone()));
                    }
                    if i.from.is_empty() { "Shared a timer with you".to_string() } else { format!("{} shared a timer with you", i.from) }
                } else if let Some(code) = &invite {
                    let view = code.starts_with("cmview1.");
                    if u.word(&mut right, top, if view { "Watch" } else { "Join" }, if view { "Watch this document live, without editing" } else { "Join the collaboration session" }, ("join", &it.id)) {
                        act = Some(Do::Join(it.id.clone()));
                    }
                    let title = it.slice_json["title"].as_str().unwrap_or("");
                    match (view, title.is_empty()) {
                        (true, false) => format!("Invited you to watch \u{201C}{title}\u{201D}"),
                        (true, true) => "Invited you to watch a collaboration session".into(),
                        (false, false) => format!("Invited you to collaborate on \u{201C}{title}\u{201D}"),
                        (false, true) => "Invited you to a collaboration session".into(),
                    }
                } else {
                    if u.word(&mut right, top, "Preview", "Look at these cards without inserting them", ("pre", &it.id)) {
                        act = Some(Do::Preview(it.id.clone()));
                    }
                    it.label.clone()
                };
                let chip = if timer.is_some() { "TMR" } else if invite.is_some() { "SES" } else { crate::dropzone::badge(&it.item_type) };
                let x = u.chip(pos2(r.min.x + 7.2, top), chip) + 6.4;
                let w = right - x;
                let mut ly = top;
                let subject = it.subject.as_deref().map(str::trim).filter(|s| !s.is_empty());
                if let Some(s) = subject {
                    css_put(u.p, pos2(x, ly), u.p.layout_job(css_job(s, 13.12, chrome::bold_family(), t.text, 0.0, w)), 13.12);
                    ly += 18.0;
                }
                let (size, col) = if subject.is_some() { (12.16, t.text_secondary) } else { (13.12, t.text) };
                css_put(u.p, pos2(x, ly), u.p.layout_job(css_job(&label, size, FontFamily::Proportional, col, 0.0, w)), size);
                let tags = if it.tags.is_empty() { String::new() } else { format!(" \u{b7} {}", it.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ")) };
                css_put(u.p, pos2(x, ly + 17.6), u.p.layout_job(css_job(&format!("{from} \u{b7} {}{tags}", rel_time(it.received_at)), 11.2, FontFamily::Proportional, t.text_muted, 0.0, w)), 11.2);
                if timer.is_none() && invite.is_none() {
                    let resp = u.click(Rect::from_min_max(r.min, pos2(right, r.max.y)), ("row", &it.id), "Click: insert at the cursor \u{b7} Alt+click: at the end");
                    if resp.clicked() {
                        act = Some(Do::Insert(it.id.clone(), u.ui.input(|i| i.modifiers.alt)));
                    }
                }
            }
            let f = RowUi { ui: u.ui, p: u.ui.painter(), t, view: u.view };
            let full = list.width();
            let any = !items.is_empty();
            let mut cells = vec![("line-people", "Join session", "Join a collaboration session with a pasted share code", "join")];
            if any {
                cells.push(("trash", "Clear", "Remove everything received", "clear"));
            }
            cells.push(("mail", "Inbox", "Open your inbox: read through everything you have received and keep notes", "inbox"));
            let w = (full - 34.0 - 4.0 * (cells.len() - 1) as f32) / cells.len() as f32;
            for (i, (icon, label, tip, id)) in cells.into_iter().enumerate() {
                if f.action(Rect::from_min_size(foot + vec2(i as f32 * (w + 4.0), 0.0), vec2(w, 27.0)), icon, label, tip, false, id) {
                    run = Some(id);
                }
            }
            if f.action(Rect::from_min_size(foot + vec2(full - 30.0, 0.0), vec2(30.0, 27.0)), "settings", "", "Collaboration settings", false, "gear") {
                run = Some("settings");
            }
        });
        let mut close = false;
        match act {
            Some(Do::Insert(id, end)) => self.insert_item(&id, end),
            Some(Do::Preview(id)) => {
                self.sharing.inbox_view = Some(InboxView::open_at(id));
                close = true;
            }
            Some(Do::Archive(id)) => {
                if let Some(i) = self.sharing.inbox.iter_mut().find(|i| i.id == id) {
                    i.archived = true;
                }
                pairing::save_inbox(&self.sharing.inbox);
            }
            Some(Do::Delete(id)) => {
                self.sharing.inbox.retain(|i| i.id != id);
                pairing::save_inbox(&self.sharing.inbox);
            }
            Some(Do::Join(id)) => {
                if let Some(code) = self.sharing.inbox.iter().find(|i| i.id == id).and_then(|i| i.invite_code()) {
                    self.join_session(&code, ctx);
                    // Used up here; a mirrored inbox keeps it on the other machine.
                    self.sharing.mirror_hidden.push(id.clone());
                    self.sharing.inbox.retain(|i| i.id != id);
                    pairing::save_inbox(&self.sharing.inbox);
                }
                close = true;
            }
            Some(Do::Timer(id)) => {
                if let Some(i) = self.sharing.inbox.iter().find(|i| i.id == id).and_then(|i| crate::sharedtimer::parse_invite(&i.item_type, &i.slice_json)) {
                    self.ask_join_timer(i, id, ctx);
                }
                close = true;
            }
            None => {}
        }
        match run {
            Some("join") => {
                self.pills.join = Some(String::new());
                close = true;
            }
            Some("clear") => {
                self.sharing.inbox.retain(|i| i.archived);
                pairing::save_inbox(&self.sharing.inbox);
            }
            Some("inbox") => {
                self.sharing.inbox_view = Some(InboxView::default());
                close = true;
            }
            Some(_) => {
                self.show_settings = true;
                self.settings_jump = Some("Collaboration");
                close = true;
            }
            None => {}
        }
        if close {
            self.pills.open = None;
        }
        r
    }

    fn dropzone_list(&mut self, ctx: &egui::Context, max: Rect) -> Rect {
        let t = chrome::tokens(ctx);
        let lay = |text: &str| {
            let mut j = egui::text::LayoutJob::default();
            j.append(text, 0.0, egui::TextFormat { font_id: egui::FontId::proportional(13.12), color: t.text, line_height: Some(17.06), ..Default::default() });
            j.wrap.max_width = max.width() - 2.0 * PAD - 14.4 - 38.2 - 28.0;
            j.wrap.max_rows = 3;
            ctx.fonts(|f| f.layout_job(j))
        };
        let rows: Vec<_> = self.dropzone.items.iter().rev().map(|i| (i.id, i.kind, i.paras.clone(), lay(&i.label), i.label.clone())).collect();
        let list_h: f32 = if rows.is_empty() { 36.0 } else { rows.iter().map(|r| r.3.size().y + 12.8).sum() };
        let mut insert = None;
        let mut remove = None;
        let mut preview = None;
        let mut lift: Option<(String, Vec<cardmirror_core::Para>)> = None;
        let mut clear = false;
        let r = self.pill_card(ctx, max, list_h, if rows.is_empty() { 0.0 } else { 36.0 }, |_, u, list, foot| {
            let mut y = list.min.y;
            if rows.is_empty() {
                css_put(u.p, pos2(list.min.x + 8.0, y + 9.6), u.p.layout_job(css_job("Drag a card or heading onto the pill, or press Ctrl+` to park the card at the cursor.", 12.48, FontFamily::Proportional, t.text_muted, 0.0, list.width() - 16.0)), 12.48);
            }
            for (id, kind, paras, g, label) in &rows {
                let h = g.size().y + 12.8;
                let r = Rect::from_min_size(pos2(list.min.x, y), vec2(list.width(), h));
                y += h;
                if u.ui.rect_contains_pointer(r.intersect(u.view)) {
                    u.p.rect_filled(r, 4.0, t.hover);
                }
                let mut right = r.max.x - 7.2;
                if u.bare(&mut right, r.min.y + 5.0, "close", "Remove", true, ("dz-del", id)) {
                    remove = Some(*id);
                }
                let x = u.chip(pos2(r.min.x + 7.2, r.min.y + 6.4), crate::dropzone::badge(kind)) + 6.4;
                u.p.galley(pos2(x, r.min.y + 6.4), g.clone(), t.text);
                let at = Rect::from_min_max(r.min, pos2(right, r.max.y)).intersect(u.view);
                let resp = u.ui.interact(at, u.ui.id().with(("dz", id)), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::PointingHand).on_hover_text("Click to insert at the cursor \u{b7} Drag into a document \u{b7} Right-click to preview");
                if resp.drag_started_by(egui::PointerButton::Primary) {
                    lift = Some((label.clone(), paras.clone()));
                }
                if resp.clicked() {
                    insert = Some(paras.clone());
                }
                if resp.secondary_clicked() {
                    preview = Some(*id);
                }
            }
            if !rows.is_empty() {
                let f = RowUi { ui: u.ui, p: u.ui.painter(), t, view: u.view };
                clear = f.action(Rect::from_min_size(foot, vec2(list.width(), 27.0)), "trash", "Clear", "Empty the dropzone", false, "dz-clear");
            }
        });
        if let Some(p) = insert {
            self.tabs[self.active].editor.send_paras(&p, false);
        }
        if let Some((label, paras)) = lift {
            self.begin_shelf_drag(&label, paras);
        }
        if let Some(id) = remove {
            self.dropzone.items.retain(|i| i.id != id);
        }
        if let Some(id) = preview {
            self.dropzone.open_preview(id);
        }
        if clear {
            self.dropzone.items.clear();
        }
        r
    }

    /// Leaving or ending the session from the pill, and pasting a code to join.
    pub(super) fn pill_dialogs(&mut self, ctx: &egui::Context) {
        if let Some(end) = self.pills.exit {
            let Some((host, watching)) = self.tabs[self.active].collab.as_ref().map(|h| (h.host, h.spectator)) else {
                self.pills.exit = None;
                return;
            };
            let (title, msg, ok) = if end {
                ("End the session for everyone?", "Participants keep their current copy.", "End Session")
            } else if host {
                ("Leave the session?", "The session keeps running for everyone else, and this copy stays as it is now. Rejoin from the Sessions list to keep editing with them.", "Leave Session")
            } else if watching {
                ("Stop watching?", "This copy stays as it is now and becomes editable.", "Stop Watching")
            } else {
                ("Leave the session?", "Your copy stays as it is now.", "Leave Session")
            };
            if let Some(yes) = chrome::confirm(ctx, "leave-session", title, msg, ok, "Cancel") {
                self.pills.exit = None;
                if yes {
                    self.leave_session(self.active, end);
                    self.say(if end { "Session ended" } else if host { "Left the session. It is still running for the others; rejoin from the Sessions list." } else { if watching { "Stopped watching" } else { "Left the session" } }, ctx);
                }
            }
        }
        if let Some(code) = self.pills.join.as_mut() {
            let done = chrome::route_dialog(ctx, "join-code", 440.0, |ui| {
                chrome::route_header(ui, "Join a session");
                let r = ui.add(egui::TextEdit::singleline(code).hint_text("Paste a share code or invite link").desired_width(f32::INFINITY).margin(egui::Margin::symmetric(8, 6)));
                if !r.has_focus() && !r.lost_focus() {
                    r.request_focus();
                }
                let enter = r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter));
                if enter { Some(true) } else { chrome::route_buttons(ui, "Join", "Cancel") }
            })
            .unwrap_or(Some(false));
            if let Some(yes) = done {
                let code = self.pills.join.take().unwrap_or_default();
                if yes && !code.trim().is_empty() {
                    self.join_session(code.trim(), ctx);
                }
            }
        }
    }
}
