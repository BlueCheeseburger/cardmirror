//! The shared timer in the app: inviting, joining, leaving and ending
//! (`collab/shared-timer.ts`). The relay side is `crate::sharedtimer`.

use eframe::egui;

use super::App;
use crate::chrome;
use crate::sharedtimer::{Event, Invite, Link, Session, Who, INVITE_MIN_VERSION, INVITE_TYPE};

#[derive(Default)]
pub struct TimerShare {
    session: Option<Session>,
    /// People to invite once the room exists: (name, code)s, what to call them, the group.
    inviting: Vec<(Vec<(String, String)>, String, Option<String>)>,
    /// An invite waiting for a yes, and the inbox row it came from.
    asking: Option<(Invite, String)>,
    /// The row to take out of the inbox once joined, and who shared it.
    joining: Option<(String, String)>,
    menu: bool,
}

impl App {
    fn timer_who(&self) -> Who {
        let n = self.settings.pairing_name.trim();
        Who { machine: self.settings.reading.timer_machine.clone(), name: if n.is_empty() { "Your partner".into() } else { n.into() } }
    }

    /// The relay to use: your own sign-in, else the invite's pass.
    fn timer_relay(&mut self, link: Option<&Link>) -> Option<crate::collab::Relay> {
        if !self.relay_creds().1.is_empty() {
            return Some(self.relay(None));
        }
        let pass = link?.guest_pass.clone()?;
        Some(self.relay(Some(&pass)))
    }

    /// The Send menu's timer button: share your timer with these people, or
    /// invite them to the one you are in.
    pub(super) fn share_timer(&mut self, to: Vec<(String, String)>, label: String, via: Option<String>, ctx: &egui::Context) {
        if !self.settings.pairing_enabled {
            return self.say("Card sharing is off, and timer invites travel through it.", ctx);
        }
        if to.is_empty() {
            return self.say(format!("{label} has no pairing code yet"), ctx);
        }
        if let Some(link) = self.settings.reading.timer_link.clone() {
            return self.invite_to_timer(&link, to, label, via, ctx);
        }
        self.timer_share.inviting.push((to, label, via));
        if self.timer_share.session.is_some() {
            return;
        }
        let Some(relay) = self.timer_relay(None) else {
            self.timer_share.inviting.clear();
            return self.say("Sharing a timer needs a relay connection. Set it up in Settings \u{2192} Collaboration.", ctx);
        };
        let who = self.timer_who();
        self.timer_share.session = Session::host(relay, who, &self.settings.reading.timer, ctx);
    }

    fn invite_to_timer(&mut self, link: &Link, to: Vec<(String, String)>, label: String, via: Option<String>, ctx: &egui::Context) {
        let from = self.timer_who().name;
        let item = serde_json::json!({ "code": link.code, "guestPass": link.guest_pass, "from": from });
        let what = format!("{from}'s shared timer (needs a CardMirror with shared timers)");
        let mut inner = crate::pairing::inner_payload(&self.sharing.keys, &from, &what, INVITE_TYPE, item, "", Some(INVITE_MIN_VERSION));
        if let Some(v) = via.filter(|v| !v.is_empty()) {
            inner["via"] = serde_json::json!(v);
        }
        self.dispatch_as(to, inner, move |r| match (r.ok, r.fail) {
            (_, 0) => format!("Shared your timer with {label} \u{2713}"),
            (0, _) => format!("Couldn't reach {label}"),
            (_, n) => format!("Shared your timer with {label} ({n} failed)"),
        }, ctx);
    }

    /// Join from the Receive menu, asking first when it would replace a
    /// timer that is in use.
    pub(super) fn ask_join_timer(&mut self, invite: Invite, row: String, ctx: &egui::Context) {
        let room = |c: &str| crate::collab::decode(c).map(|d| d.room);
        let Some(new) = room(&invite.code) else {
            self.forget_invite(&row);
            return self.say("This timer invite can't be read.", ctx);
        };
        if self.settings.reading.timer_link.as_ref().is_some_and(|l| room(&l.code) == Some(new)) {
            self.forget_invite(&row);
            let who = if invite.from.is_empty() { "your partner" } else { &invite.from };
            return self.say(format!("You're already in {who}'s shared timer."), ctx);
        }
        let t = &self.settings.reading.timer;
        if self.settings.reading.timer_link.is_some() || t.running || t.speech_base_ms > 0 || t.stopwatch {
            self.timer_share.asking = Some((invite, row));
        } else {
            self.join_timer(invite, row, ctx);
        }
    }

    fn forget_invite(&mut self, row: &str) {
        self.sharing.inbox.retain(|i| i.id != row);
        crate::pairing::save_inbox(&self.sharing.inbox);
    }

    fn join_timer(&mut self, invite: Invite, row: String, ctx: &egui::Context) {
        if self.settings.reading.timer_link.is_some() {
            self.leave_timer(false, true, ctx);
        }
        let link = Link { code: invite.code, guest_pass: invite.guest_pass, host: false, host_name: invite.from.clone() };
        let Some(relay) = self.timer_relay(Some(&link)) else {
            return self.say("Joining a shared timer needs a relay connection. Set it up in Settings \u{2192} Collaboration.", ctx);
        };
        let who = self.timer_who();
        self.timer_share.session = Session::join(relay, who, &link, true, &self.settings.reading.timer, ctx);
        self.timer_share.joining = Some((row, if invite.from.is_empty() { "your partner".into() } else { invite.from }));
        self.settings.reading.timer_link = Some(link);
        if !self.settings.reading.timer.visible {
            self.settings.reading.timer.set_visible(true, crate::reading::now_ms());
        }
    }

    /// Leave (the time stays, as your own), or end it for everyone.
    pub(super) fn leave_timer(&mut self, end: bool, quiet: bool, ctx: &egui::Context) {
        if let Some(s) = self.timer_share.session.take() {
            s.leave(end);
        }
        self.settings.reading.timer_link = None;
        self.timer_share.joining = None;
        if !quiet {
            self.say(if end { "Ended the shared timer for everyone." } else { "Left the shared timer. Your timer is your own again." }, ctx);
        }
    }

    /// `sharedTimerLeave`, and the icon under \u{21bb}.
    pub(super) fn timer_share_menu(&mut self, ctx: &egui::Context) {
        if self.settings.reading.timer_link.is_none() {
            return self.say("You're not in a shared timer. Share yours from the Send menu's timer button.", ctx);
        }
        self.timer_share.menu = true;
    }

    /// Every frame: send what was pressed here, take in what others did.
    pub(super) fn shared_timer_tick(&mut self, now: i64, ctx: &egui::Context) {
        if std::mem::take(&mut self.settings.reading.timer_menu) {
            self.timer_share_menu(ctx);
        }
        // Reconnect after a restart.
        if self.timer_share.session.is_none() {
            let Some(link) = self.settings.reading.timer_link.clone() else {
                self.settings.reading.timer_online = false;
                return;
            };
            let Some(relay) = self.timer_relay(Some(&link)) else { return };
            let who = self.timer_who();
            self.timer_share.session = Session::join(relay, who, &link, false, &self.settings.reading.timer, ctx);
        }
        let Some(mut s) = self.timer_share.session.take() else { return };
        s.local(&self.settings.reading.timer);
        let events = s.poll(&mut self.settings.reading.timer, now);
        self.settings.reading.timer_online = s.online;
        self.timer_share.session = Some(s);
        let own = |app: &mut Self| {
            app.timer_share.session = None;
            app.settings.reading.timer_link = None;
        };
        for e in events {
            match e {
                Event::Hosted(link) => {
                    self.settings.reading.timer_link = Some(link.clone());
                    for (to, label, via) in std::mem::take(&mut self.timer_share.inviting) {
                        self.invite_to_timer(&link, to, label, via, ctx);
                    }
                }
                Event::Joined => {
                    if let Some((row, who)) = self.timer_share.joining.take() {
                        self.forget_invite(&row);
                        self.say(format!("Joined {who}'s timer"), ctx);
                    }
                }
                Event::Failed(_, gone) => {
                    let hosting = !std::mem::take(&mut self.timer_share.inviting).is_empty();
                    let joining = self.timer_share.joining.take();
                    own(self);
                    match joining {
                        _ if hosting => self.say("Couldn't reach the relay to share your timer.", ctx),
                        Some((row, who)) if gone => {
                            self.forget_invite(&row);
                            self.say(format!("{who}'s shared timer has already ended."), ctx);
                        }
                        Some((_, who)) => self.say(format!("Couldn't reach {who}'s shared timer. Try again in a moment."), ctx),
                        None => self.say("The shared timer has ended. Your timer is your own again.", ctx),
                    }
                }
                Event::Said(m) => self.say(m, ctx),
                Event::Ended => {
                    let by = self.settings.reading.timer_link.as_ref().map(|l| l.host_name.clone()).filter(|n| !n.is_empty()).unwrap_or_else(|| "The host".into());
                    own(self);
                    self.say(format!("{by} ended the shared timer. Your timer is your own again."), ctx);
                }
                Event::Full => {
                    own(self);
                    self.say("This shared timer is full.", ctx);
                }
                Event::State(..) | Event::Online(_) => {}
            }
        }
    }

    pub(super) fn shared_timer_dialogs(&mut self, ctx: &egui::Context) {
        if let Some((invite, _)) = &self.timer_share.asking {
            let who = if invite.from.is_empty() { "your partner" } else { invite.from.as_str() };
            let (title, msg, ok) = match &self.settings.reading.timer_link {
                Some(l) => (
                    format!("Leave it and join {who}'s?"),
                    format!("You're in {}. You can only be in one at a time.", if l.host { "a timer you shared".to_string() } else { format!("{}'s shared timer", if l.host_name.is_empty() { "a partner" } else { &l.host_name }) }),
                    "Leave and join",
                ),
                None => (format!("Join {who}'s timer?"), format!("Your timer switches to {who}'s, and stays in step with it until you leave."), "Join"),
            };
            if let Some(yes) = chrome::confirm(ctx, "join-timer", &title, &msg, ok, "Cancel") {
                let (invite, row) = self.timer_share.asking.take().unwrap();
                if yes {
                    self.join_timer(invite, row, ctx);
                }
            }
        }
        if self.timer_share.menu {
            let Some(link) = self.settings.reading.timer_link.clone() else {
                self.timer_share.menu = false;
                return;
            };
            let title = if link.host { "Your shared timer".to_string() } else { format!("{}'s shared timer", if link.host_name.is_empty() { "Your partner" } else { &link.host_name }) };
            let detail = if link.host { "Leave it to keep your time as your own while the others carry on, or end it for everyone." } else { "Leaving keeps the time where it is, as your own timer again." };
            let pick = chrome::route_dialog(ctx, "shared-timer", 420.0, |ui| {
                chrome::route_header(ui, &title);
                ui.add(egui::Label::new(egui::RichText::new(detail).size(13.6).color(chrome::tokens_ui(ui).text_muted)).wrap());
                let w = ui.available_width();
                let mut pick = None;
                if link.host && chrome::route_card(ui, egui::vec2(w, 48.0), "End for everyone", "The others are told, and keep their time", None, false, false, true).clicked() {
                    pick = Some(Some(true));
                }
                if chrome::route_card(ui, egui::vec2(w, 48.0), if link.host { "Leave" } else { "Leave shared timer" }, "Your timer is your own again", None, false, false, true).clicked() {
                    pick = Some(Some(false));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.button("Cancel").clicked() {
                        pick = Some(None);
                    }
                });
                pick
            })
            .unwrap_or(Some(None));
            if let Some(p) = pick {
                self.timer_share.menu = false;
                if let Some(end) = p {
                    self.leave_timer(end, false, ctx);
                }
            }
        }
    }
}
