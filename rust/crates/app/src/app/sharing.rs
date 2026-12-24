//! The Send and Receive pills, the Inbox, and their settings
//! (`send-pill-ui.ts`, `receive-pill-ui.ts`, `inbox-modal.ts`,
//! `send-to-starred.ts`, `contacts-ui.ts`). The wire side is
//! `crate::pairing`.

use std::sync::mpsc::{channel, Receiver};

use cardmirror_core::sharing as sh;
use cardmirror_core::Para;
use eframe::egui::{self, Color32, Key, RichText};

use crate::pairing::{self, Contact, InboxItem, Keystore, Link, Mailbox};

use super::App;
use crate::chrome;

/// The subject dialog: who it goes to, and the subject so far.
pub struct SubjectPrompt {
    targets: Vec<(String, String)>,
    /// What to call the recipient(s) in the heading, and the group name stamped
    /// on the card, when the target is a group.
    label: Option<String>,
    via: Option<String>,
    subject: String,
    /// Send custom: a pasted one-off code and the ticked contacts.
    custom: bool,
    code: String,
    picks: Vec<bool>,
    /// Sections dropped on the recipient, sent in place of the card at the cursor.
    paras: Option<Vec<Para>>,
}

use super::inbox::InboxView;

pub struct Sharing {
    pub keys: Keystore,
    pub mailbox: Mailbox,
    pub inbox: Vec<InboxItem>,
    /// The inbox kept on this person's other machine too (`crate::mirror`):
    /// the engine, what it holds and is remembered, and the relay sign-in it uses.
    mirror: Option<crate::mirror::Mirror>,
    mirror_saved: crate::mirror::Saved,
    mirror_paused: bool,
    mirror_for: Option<(String, String)>,
    mirror_base: Vec<InboxItem>,
    /// Taken off this machine only (a session invite that was joined).
    pub(super) mirror_hidden: Vec<String>,
    mirror_code: String,
    mirror_error: Option<&'static str>,
    was_live: bool,
    pub link: Link,
    pub send_open: bool,
    pub receive_open: bool,
    pub(super) subject: Option<SubjectPrompt>,
    pub inbox_view: Option<InboxView>,
    /// Settings: a contact being added.
    new_name: String,
    new_code: String,
    sends: Vec<Receiver<String>>,
    /// Settings: a group being added, and a pasted code to block.
    new_group: String,
    block_code: String,
    /// The Receive pill's flash: until when it is lit, and (for "keep
    /// flashing") when it last pulsed.
    pub(super) flash_until: f64,
    pub(super) flash_repeat: bool,
    pub(super) last_pulse: f64,
    /// The recent-senders ledger has been filled from the inbox as loaded.
    ledger_seeded: bool,
}

impl Default for Sharing {
    fn default() -> Self {
        Sharing {
            keys: Keystore::load_or_create(pairing::keys_path()),
            mailbox: Mailbox::default(),
            inbox: pairing::load_inbox(),
            mirror: None,
            mirror_saved: crate::mirror::saved_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice(&b).ok()).unwrap_or_default(),
            mirror_paused: false,
            mirror_for: None,
            mirror_base: Vec::new(),
            mirror_hidden: Vec::new(),
            mirror_code: String::new(),
            mirror_error: None,
            was_live: false,
            link: Link::Off,
            send_open: false,
            receive_open: false,
            subject: None,
            inbox_view: None,
            new_name: String::new(),
            new_code: String::new(),
            sends: Vec::new(),
            new_group: String::new(),
            block_code: String::new(),
            flash_until: 0.0,
            flash_repeat: false,
            last_pulse: 0.0,
            ledger_seeded: false,
        }
    }
}

/// Who a message is from (`resolveSender`): your name for them, else the name
/// they gave, else the end of their code; with the group it came through.
pub(super) fn sender_label_with(contacts: &[Contact], it: &InboxItem) -> String {
    let via = |n: String| match &it.via {
        Some(v) => format!("{n} · {v}"),
        None => n,
    };
    if !it.sender_code.is_empty() {
        if let Some(c) = contacts.iter().find(|c| c.code == it.sender_code && !c.name.is_empty()) {
            return via(c.name.clone());
        }
    }
    if !it.sender_name.is_empty() {
        return via(it.sender_name.clone());
    }
    let n = it.sender_code.chars().count();
    if n >= 4 {
        return format!("…{}", it.sender_code.chars().skip(n - 4).collect::<String>());
    }
    "Unknown sender".into()
}

pub(super) fn when(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms as i64).single().map(|t| t.format("%b %-d, %-I:%M %p").to_string()).unwrap_or_default()
}

impl SubjectPrompt {
    /// A subject for the card at the cursor, going to these people.
    pub(super) fn to(targets: Vec<(String, String)>, label: Option<String>, via: Option<String>) -> Self {
        SubjectPrompt { targets, label, via, subject: String::new(), custom: false, code: String::new(), picks: Vec::new(), paras: None }
    }

    /// ... or for these sections instead, dropped on them.
    pub(super) fn of(mut self, paras: Option<Vec<Para>>) -> Self {
        self.paras = paras;
        self
    }

    /// Send custom: pick among `n` contacts, or paste a code.
    pub(super) fn custom(n: usize) -> Self {
        SubjectPrompt { targets: Vec::new(), label: None, via: None, subject: String::new(), custom: true, code: String::new(), picks: vec![false; n], paras: None }
    }
}

/// A person's color, from their pairing code (`.pmd-pairing-swatch`).
fn swatch(ui: &mut egui::Ui, code: &str, tip: &str) {
    let Some(hue) = cardmirror_core::usercolor::hue_for_code(code) else { return };
    let (r, resp) = ui.allocate_exact_size(egui::vec2(12.0, 12.0), egui::Sense::hover());
    ui.painter().circle_filled(r.center(), 6.0, crate::editor::hsl(hue, 0.7, 0.45));
    resp.on_hover_text(tip);
}

impl App {
    fn sharing_on(&self) -> bool {
        self.settings.pairing_enabled
    }

    /// Keep the mailbox connected and take in what arrived.
    pub(super) fn sharing_frame(&mut self, ctx: &egui::Context) {
        let on = self.sharing_on() && !self.settings.relay_url.trim().is_empty();
        self.account_frame(ctx);
        let (url, token, routing) = self.relay_creds();
        let keys = self.sharing.keys.clone();
        self.sharing.mailbox.ensure(on, &url, &token, routing.is_some(), &keys, ctx);
        if !on {
            self.sharing.link = Link::Off;
        }
        let mut changed = false;
        let mut arrived: Vec<InboxItem> = Vec::new();
        if let Some(rx) = &self.sharing.mailbox.rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    pairing::Event::Mirror(from, env) => {
                        if let Some(m) = &self.sharing.mirror {
                            let _ = m.tx.send(crate::mirror::Ask::Receive(from, env));
                        }
                    }
                    pairing::Event::Item(it) => {
                        if !self.sharing.inbox.iter().any(|x| x.id == it.id) {
                            arrived.push(it.clone());
                            self.sharing.inbox.push(it);
                            changed = true;
                        }
                    }
                    pairing::Event::Link(l) => self.sharing.link = l,
                }
            }
        }
        if changed {
            pairing::save_inbox(&self.sharing.inbox);
        }
        // A round's log notes what arrived during it, each item once.
        for i in &arrived {
            let label = i.subject.as_deref().unwrap_or(&i.label);
            crate::round::log(cardmirror_core::round_mode::entry(serde_json::json!({ "k": "card-in", "name": i.sender_name, "code": i.sender_code, "label": label, "type": i.item_type })), Some(&format!("in:{}", i.id)));
        }
        // Everyone who has sent a card or an invite stays blockable once the
        // message is gone: record them as items arrive (and those already here at start).
        let seen: Vec<InboxItem> = if self.sharing.ledger_seeded { arrived.clone() } else { self.sharing.inbox.clone() };
        self.sharing.ledger_seeded = true;
        if !seen.is_empty() {
            let items: Vec<(String, String, u64)> = seen.iter().map(|i| (i.sender_code.clone(), i.sender_name.clone(), i.received_at)).collect();
            self.settings.recent_senders = sh::merge_recent_senders(&self.settings.recent_senders, &items, sh::RECENT_SENDERS_CAP);
        }
        // The Receive pill flashes for what the user can see (not blocked senders).
        let blocked = self.settings.blocked_codes.clone();
        if arrived.iter().any(|i| !i.archived && !sh::is_blocked(&i.sender_code, &blocked)) {
            let mode = self.settings.receive_flash.as_str();
            if mode != "off" {
                let now = ctx.input(|i| i.time);
                self.sharing.flash_until = now + 0.7;
                self.sharing.last_pulse = now;
                self.sharing.flash_repeat = mode == "repeat";
                ctx.request_repaint_after(std::time::Duration::from_millis(750));
            }
        }
        self.mirror_frame(on, ctx);
        let mut msgs = Vec::new();
        self.sharing.sends.retain(|rx| match rx.try_recv() {
            Ok(m) => {
                msgs.push(m);
                false
            }
            Err(std::sync::mpsc::TryRecvError::Empty) => true,
            Err(_) => false,
        });
        for m in msgs {
            self.say(m, ctx);
        }
        self.subject_window(ctx);
        self.inbox_window(ctx);
    }

    /// Why the inbox can't be mirrored right now.
    fn mirror_unavailable(&mut self) -> Option<&'static str> {
        if !self.sharing_on() {
            Some("off")
        } else if !self.official_relay() {
            Some("selfHosted")
        } else if self.relay_creds().2.is_none() {
            Some("noAccount")
        } else {
            None
        }
    }

    /// Keep this machine's inbox and its mirror in step.
    fn mirror_frame(&mut self, on: bool, ctx: &egui::Context) {
        use crate::mirror::{local_changes, Ask, Event, Mirror};
        let usable = on && self.mirror_unavailable().is_none();
        let (url, token, routing) = self.relay_creds();
        let want = usable.then(|| (token.clone(), self.sharing.keys.own_code()));
        let s = &mut self.sharing;
        if s.mirror_for != want {
            s.mirror_for = want;
            s.mirror = None;
            if usable {
                let relay = crate::collab::Relay::new(&url, &token).with_routing(routing);
                let label = crate::app::accountui::device_label();
                s.mirror_base = s.inbox.clone();
                s.mirror = Some(Mirror::start(relay, &s.keys.own_code(), &label, s.mirror_saved.clone(), s.inbox.clone(), ctx.clone()));
            }
        }
        // Back online: level the two.
        let live = matches!(s.link, Link::Live | Link::Polling);
        if live && !s.was_live {
            if let Some(m) = &s.mirror {
                let _ = m.tx.send(Ask::CatchUp);
            }
        }
        s.was_live = live;
        let Some(m) = &s.mirror else { return };
        // What was done here since the last look.
        let me = s.keys.own_routing_id();
        let (put, mut gone) = local_changes(&s.mirror_base, &mut s.inbox, &me, crate::reading::now_ms() as f64);
        let hidden = std::mem::take(&mut s.mirror_hidden);
        gone.retain(|g| !hidden.contains(g));
        let mut save = false;
        if !put.is_empty() || !gone.is_empty() || !hidden.is_empty() {
            let _ = m.tx.send(Ask::Local { put, gone, hidden });
            s.mirror_base = s.inbox.clone();
            save = true;
        }
        let mut say = Vec::new();
        while let Ok(e) = m.rx.try_recv() {
            match e {
                Event::Status(saved, paused) => {
                    s.mirror_paused = paused;
                    if saved != s.mirror_saved {
                        s.mirror_saved = saved;
                        if let (Some(p), Ok(b)) = (crate::mirror::saved_path(), serde_json::to_vec(&s.mirror_saved)) {
                            let _ = crate::persist::write_atomic(&p, &b);
                        }
                    }
                    s.mirror_error = None;
                }
                Event::Say(m) => say.push(m),
                Event::Refused(why) => s.mirror_error = Some(crate::mirror::error_text(why)),
                Event::Inbox { put, gone } => {
                    s.inbox.retain(|i| !gone.contains(&i.id));
                    for p in put {
                        match s.inbox.iter_mut().find(|i| i.id == p.id) {
                            Some(i) => *i = p,
                            None => s.inbox.push(p),
                        }
                    }
                    s.mirror_base = s.inbox.clone();
                    save = true;
                }
            }
        }
        if save {
            pairing::save_inbox(&s.inbox);
        }
        for m in say {
            self.say(m, ctx);
        }
    }

    /// Turn mirroring off before this machine stops being who it was (a new
    /// pairing code, or leaving the account).
    pub(super) fn end_mirror(&mut self, why: &'static str) {
        if let Some(m) = &self.sharing.mirror {
            if self.sharing.mirror_saved.link.is_some() {
                let _ = m.tx.send(crate::mirror::Ask::Unlink(why));
                self.sharing.mirror_saved = Default::default();
                if let Some(p) = crate::mirror::saved_path() {
                    let _ = std::fs::remove_file(p);
                }
            }
        }
    }

    /// Settings → Collaboration → Mirror your inbox on your other machine.
    fn mirror_settings(&mut self, ui: &mut egui::Ui) {
        use crate::mirror::{error_text, status_text, Ask};
        let off = self.mirror_unavailable();
        let s = &mut self.sharing;
        crate::settings_rows::below(ui, "pairingMirrorPartner", |ui| {
            let link = s.mirror_saved.link.clone();
            ui.horizontal(|ui| {
                if link.is_some() {
                    ui.label(status_text(link.as_ref(), s.mirror_paused));
                    if ui.button("Unlink").clicked() {
                        if let Some(m) = &s.mirror {
                            let _ = m.tx.send(Ask::Unlink("user"));
                        }
                    }
                } else {
                    ui.add_enabled(off.is_none(), egui::TextEdit::singleline(&mut s.mirror_code).hint_text("Your other machine's pairing code").desired_width(330.0));
                    if ui.add_enabled(off.is_none() && !s.mirror_code.trim().is_empty(), egui::Button::new("Mirror")).clicked() {
                        s.mirror_error = None;
                        if let Some(m) = &s.mirror {
                            let _ = m.tx.send(Ask::Link(std::mem::take(&mut s.mirror_code)));
                        }
                    }
                }
            });
            if let Some(e) = off.filter(|_| link.is_none()).map(error_text).or(s.mirror_error) {
                ui.label(RichText::new(e).color(crate::chrome::tokens_ui(ui).text_muted));
            }
        });
    }

    /// The card, section or selection at the cursor, with its label and kind.
    fn unit_to_send(&mut self) -> Option<(Vec<Para>, String, &'static str)> {
        let paras = self.tabs[self.active].editor.capture();
        if paras.is_empty() || paras.iter().all(|p| p.text().trim().is_empty()) {
            return None;
        }
        let (label, kind) = crate::dropzone::label_for(&paras);
        Some((paras, label, kind))
    }

    /// Send the card at the cursor to these contacts (name, code).
    fn send_card(&mut self, targets: Vec<(String, String)>, subject: &str, ctx: &egui::Context) {
        self.send_card_via(targets, None, None, subject, ctx);
    }

    /// Send the card at the cursor; to a group, `label` names it in "Sent to …"
    /// and `via` is the group name stamped on the card for the recipients.
    pub(super) fn send_card_via(&mut self, targets: Vec<(String, String)>, label: Option<String>, via: Option<String>, subject: &str, ctx: &egui::Context) {
        let Some((paras, item_label, kind)) = self.unit_to_send() else {
            return self.say("Put the cursor in a card (or select something) to send it.", ctx);
        };
        self.send_paras(&paras, &item_label, kind, targets, label, via, subject, ctx);
    }

    /// Send these paragraphs (the card at the cursor, or a section dropped on a recipient).
    #[allow(clippy::too_many_arguments)]
    fn send_paras(&mut self, paras: &[Para], item_label: &str, kind: &str, targets: Vec<(String, String)>, label: Option<String>, via: Option<String>, subject: &str, ctx: &egui::Context) {
        if self.settings.relay_url.trim().is_empty() {
            return self.say("Set the relay URL and token in Settings → Collaboration first.", ctx);
        }
        if targets.is_empty() {
            return self.say("That group has no recipients to send to.", ctx);
        }
        let mut inner = pairing::inner_payload(&self.sharing.keys, &self.sender_name(), item_label, kind, cardmirror_core::native::slice_json(paras), subject, None);
        if let Some(v) = via.filter(|v| !v.is_empty()) {
            inner["via"] = serde_json::json!(v);
        }
        self.dispatch_labelled(targets, label, inner, ctx);
    }

    fn sender_name(&self) -> String {
        let n = self.settings.pairing_name.trim();
        if n.is_empty() { self.settings.user_name.trim().to_string() } else { n.to_string() }
    }

    fn dispatch(&mut self, targets: Vec<(String, String)>, inner: serde_json::Value, ctx: &egui::Context) {
        self.dispatch_labelled(targets, None, inner, ctx);
    }

    /// Send in the background and say how it went in the caller's words.
    pub(super) fn dispatch_as(&mut self, targets: Vec<(String, String)>, inner: serde_json::Value, say: impl Fn(pairing::SendResult) -> String + Send + 'static, ctx: &egui::Context) {
        let relay = self.relay(None);
        let item = &inner["item"];
        let label = inner["subject"].as_str().filter(|s| !s.is_empty()).unwrap_or(item["label"].as_str().unwrap_or(""));
        let mut sent_to: Vec<serde_json::Value> = Vec::new();
        for (name, code) in targets.iter().filter(|t| !t.1.is_empty()) {
            if !sent_to.iter().any(|x| x["code"] == code.as_str()) {
                sent_to.push(serde_json::json!({ "code": code, "name": name }));
            }
        }
        let mut note = cardmirror_core::round_mode::entry(serde_json::json!({ "k": "card-out", "label": label, "type": item["type"], "to": sent_to }));
        let is_item = item.is_object();
        let codes: Vec<String> = targets.into_iter().map(|t| t.1).collect();
        let (tx, rx) = channel();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let r = pairing::send(&relay, &codes, &inner);
            if is_item && r.ok > 0 {
                note.insert("delivered".into(), r.ok.into());
                crate::round::log(note, None);
            }
            let _ = tx.send(say(r));
            c.request_repaint();
        });
        self.sharing.sends.push(rx);
    }

    fn dispatch_labelled(&mut self, targets: Vec<(String, String)>, name: Option<String>, inner: serde_json::Value, ctx: &egui::Context) {
        let label = name.unwrap_or_else(|| match targets.as_slice() {
            [(n, _)] => if n.is_empty() { "that code".to_string() } else { n.clone() },
            t => format!("{} recipients", t.len()),
        });
        self.dispatch_as(targets, inner, move |r| pairing::outcome_text(&label, r), ctx);
    }

    /// The recipients as (name, code).
    pub(super) fn contact_pairs(&self) -> Vec<(String, String)> {
        self.settings.contacts.iter().map(|c| (c.name.clone(), c.code.clone())).collect()
    }

    /// What is starred: a group, else the starred recipient.
    fn starred(&self) -> Option<sh::Starred> {
        match &self.settings.starred_group {
            Some(id) => Some(sh::Starred::Group(id.clone())),
            None => self.settings.contacts.iter().find(|c| c.starred).map(|c| sh::Starred::Partner(c.code.clone())),
        }
    }

    /// Send to Starred: the starred recipient or group, no list.
    pub(super) fn send_to_starred(&mut self, ctx: &egui::Context) {
        let star = self.starred();
        if star.is_none() {
            return self.say("Star a recipient or group first (Settings → Collaboration → Recipients).", ctx);
        }
        match sh::starred_target(star.as_ref(), &self.contact_pairs(), &self.settings.groups) {
            Some(t) if t.recipients.is_empty() => self.say(format!("{} has no recipients to send to.", t.label), ctx),
            Some(t) => self.send_card_via(t.recipients, Some(t.label), t.via, "", ctx),
            None => self.say("The starred recipient or group is gone. Star another (Settings → Collaboration).", ctx),
        }
    }

    /// Whether a sender is blocked.
    pub(super) fn is_blocked(&self, it: &InboxItem) -> bool {
        sh::is_blocked(&it.sender_code, &self.settings.blocked_codes)
    }

    /// Who a message is from: your name for them, else the name they gave, else
    /// the end of their code; with the group it came through (`resolveSender`).
    pub(super) fn sender_label(&self, it: &InboxItem) -> String {
        sender_label_with(&self.settings.contacts, it)
    }

    /// Sections dragged onto a recipient or group.
    pub(super) fn send_sections(&mut self, paras: &[Para], t: sh::Target, ctx: &egui::Context) {
        let (label, kind) = crate::dropzone::label_for(paras);
        self.send_paras(paras, &label, kind, t.recipients, Some(t.label), t.via, "", ctx);
    }

    /// Invite a contact into the active document's session (`room-invite`):
    /// to edit, or (`view`) to watch with the view code. The envelope
    /// carries `roomInviteFloor`'s version floor, so a build that can't
    /// join gets the update notice instead of a Join button.
    fn invite(&mut self, c: &Contact, view: bool, ctx: &egui::Context) {
        self.invite_to(vec![(c.name.clone(), c.code.clone())], view, ctx);
    }

    pub(super) fn invite_to(&mut self, to: Vec<(String, String)>, view: bool, ctx: &egui::Context) {
        let Some(h) = self.tabs[self.active].collab.as_ref() else { return };
        let view = view || h.spectator;
        let code = if view { h.view_code() } else { h.share_code.clone() };
        let floor = if view { crate::collab::SPECTATOR_MIN_VERSION } else { crate::collab::MOVABLE_ROOMS_MIN_VERSION };
        let title = self.tabs[self.active].title.clone();
        let item = serde_json::json!({ "shareCode": code, "title": title });
        let inner = pairing::inner_payload(&self.sharing.keys, &self.sender_name(), if title.is_empty() { "Collaboration session" } else { &title }, pairing::ROOM_INVITE_ITEM_TYPE, item, "", Some(floor));
        self.dispatch(to, inner, ctx);
    }

    /// Invite Starred Partner: the starred recipient or group into this document's session.
    pub(super) fn invite_starred(&mut self, ctx: &egui::Context) {
        if self.tabs[self.active].collab.is_none() {
            return self.say("This document has no active session. Start one first.", ctx);
        }
        if !self.sharing_on() {
            return self.say("Card sharing is off. Invites travel through it.", ctx);
        }
        let star = self.starred();
        match sh::starred_target(star.as_ref(), &self.contact_pairs(), &self.settings.groups) {
            None => self.say("Star a recipient or group first (Settings → Collaboration → Recipients).", ctx),
            Some(t) if t.recipients.is_empty() => self.say(format!("{} has no recipients yet.", t.label), ctx),
            Some(t) => self.invite_to(t.recipients, false, ctx),
        }
    }

    /// Preview Received Card: look at the newest received card in the Inbox without inserting it.
    pub(super) fn preview_latest_received(&mut self, ctx: &egui::Context) {
        let latest = self.sharing.inbox.iter().filter(|i| !i.archived && i.invite_code().is_none() && !self.is_blocked(i)).max_by_key(|i| i.received_at).map(|i| i.id.clone());
        match latest {
            Some(id) => self.sharing.inbox_view = Some(InboxView::open_at(id)),
            None => self.say("Nothing received yet.", ctx),
        }
    }

    pub(super) fn unread(&self) -> usize {
        self.sharing.inbox.iter().filter(|i| !i.archived && !i.read && !self.is_blocked(i)).count()
    }

    pub(super) fn insert_item(&mut self, id: &str, at_end: bool) {
        let Some(it) = self.sharing.inbox.iter_mut().find(|i| i.id == id) else { return };
        it.read = true;
        let paras = it.paras();
        pairing::save_inbox(&self.sharing.inbox);
        let e = &mut self.tabs[self.active].editor;
        // Read mode keeps the reading position: received cards go to the end.
        if e.read_mode {
            e.append_received(&paras);
            return;
        }
        if at_end {
            let last = e.doc.paras.len() - 1;
            e.sel = cardmirror_core::Selection::caret(cardmirror_core::Pos::new(last, e.doc.paras[last].len()));
        }
        e.insert_paras(&paras);
    }

    /// Ctrl+P / Ctrl+Alt+Shift+P: the newest received card, without the pill.
    pub(super) fn insert_latest_received(&mut self, at_end: bool, ctx: &egui::Context) {
        let latest = self.sharing.inbox.iter().filter(|i| !i.archived && i.invite_code().is_none() && !self.is_blocked(i)).max_by_key(|i| i.received_at).map(|i| i.id.clone());
        match latest {
            Some(id) => self.insert_item(&id, at_end),
            None => self.say("Nothing received yet.", ctx),
        }
    }


    fn subject_window(&mut self, ctx: &egui::Context) {
        let Some(p) = self.sharing.subject.as_mut() else { return };
        let contacts = self.settings.contacts.clone();
        let tk = chrome::tokens(ctx);
        let answer = chrome::route_dialog(ctx, "send-subject", 420.0, |ui| {
            let label = |ui: &mut egui::Ui, t: &str| ui.label(RichText::new(t).size(13.6).color(tk.text_muted));
            if p.custom {
                chrome::route_header(ui, "Send custom");
                for (k, c) in contacts.iter().enumerate() {
                    if let Some(pk) = p.picks.get_mut(k) {
                        ui.checkbox(pk, &c.name);
                    }
                }
                label(ui, "Or a pairing code (a one-off send; nothing is saved)");
                chrome::prompt_field(ui, &mut p.code, "cmk1.…");
            } else {
                chrome::route_header(ui, &format!("Send to {}", p.label.as_deref().unwrap_or_else(|| p.targets.first().map(|t| t.0.as_str()).unwrap_or(""))));
            }
            label(ui, "Subject (optional)");
            let r = chrome::prompt_field(ui, &mut p.subject, "");
            if ui.memory(|m| m.focused().is_none()) {
                r.request_focus();
            }
            p.subject = p.subject.chars().take(pairing::SUBJECT_MAX).collect();
            let s = pairing::clean_subject(&p.subject);
            label(ui, &if s.is_empty() { "They'll see the card's name.".to_string() } else { format!("They'll see “{s}” above the card's name.") });
            chrome::route_buttons(ui, "Send", "Cancel")
        });
        let go = answer == Some(Some(true));
        if answer.is_none_or(|a| a == Some(false)) {
            self.sharing.subject = None;
            return;
        }
        if go {
            let p = self.sharing.subject.take().unwrap();
            let mut targets = p.targets.clone();
            if p.custom {
                targets.extend(contacts.iter().zip(&p.picks).filter(|(_, on)| **on).map(|(c, _)| (c.name.clone(), c.code.clone())));
                if !p.code.trim().is_empty() {
                    match pairing::normalize_code(&p.code) {
                        Some(code) => targets.push((String::new(), code)),
                        None => return self.say("That isn't a pairing code.", ctx),
                    }
                }
            }
            if targets.is_empty() {
                return self.say("Pick a recipient or paste a pairing code.", ctx);
            }
            match &p.paras {
                Some(paras) => {
                    let (label, kind) = crate::dropzone::label_for(paras);
                    self.send_paras(paras, &label, kind, targets, p.label.clone(), p.via.clone(), &p.subject, ctx);
                }
                None => self.send_card_via(targets, p.label.clone(), p.via.clone(), &p.subject, ctx),
            }
        }
    }

    /// Settings → Collaboration: turning sharing on, your code, recipients.
    pub(super) fn sharing_settings(&mut self, ui: &mut egui::Ui, ctx: &egui::Context) {
        use crate::settings_rows as row;
        row::chk(ui, "pairingEnabled", &mut self.settings.pairing_enabled);
        if !self.settings.pairing_enabled {
            ui.disable();
        }
        let code = self.sharing.keys.own_code();
        let mut regen = false;
        row::below(ui, "pairingOwnCode", |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut code.as_str()).desired_width(330.0));
                swatch(ui, &code, "Your color in co-editing: your caret, your dot, and beside your name for others");
                if ui.button("Copy").clicked() {
                    ui.ctx().copy_text(code.clone());
                }
                regen = ui.button("Regenerate").on_hover_text("A new code: anyone using the old one can no longer send to you").clicked();
            });
        });
        if regen {
            self.end_mirror("user");
            self.sharing.keys.regenerate();
        }
        row::below(ui, "pairingConnectedUntil", |ui| self.account_settings_ui(ui, ctx));
        self.mirror_settings(ui);
        row::text(ui, "pairingDisplayName", &mut self.settings.pairing_name, "shown on cards you send");
        row::below(ui, "pairingPartners", |ui| {
        let mut remove = None;
        let mut star = None;
        let group_starred = self.settings.starred_group.is_some();
        for (k, c) in self.settings.contacts.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let on = c.starred && !group_starred;
                if ui.selectable_label(on, if on { "★" } else { "☆" }).on_hover_text("Send to Starred goes here").clicked() {
                    star = Some(k);
                }
                let whose = if c.name.trim().is_empty() { "Their color in co-editing".to_string() } else { format!("{}'s color in co-editing", c.name.trim()) };
                swatch(ui, &c.code, &whose);
                ui.add(egui::TextEdit::singleline(&mut c.name).desired_width(140.0));
                ui.weak(format!("{}…", c.code.chars().take(14).collect::<String>()));
                ui.checkbox(&mut c.hidden, "Hidden").on_hover_text("Leave out of the Send pill (still a recipient)");
                if ui.small_button("✖").on_hover_text("Remove").clicked() {
                    remove = Some(k);
                }
            });
        }
        if let Some(k) = star {
            let was = self.settings.contacts[k].starred && self.settings.starred_group.is_none();
            for c in &mut self.settings.contacts {
                c.starred = false;
            }
            self.settings.contacts[k].starred = !was;
            // One star across recipients and groups.
            self.settings.starred_group = None;
        }
        if let Some(k) = remove {
            self.settings.contacts.remove(k);
            // A group keeps only recipients that still exist.
            let known: Vec<String> = self.settings.contacts.iter().map(|c| c.code.clone()).collect();
            for g in &mut self.settings.groups {
                g.member_codes.retain(|c| known.contains(c));
            }
        }
        let mut add = false;
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut self.sharing.new_name).hint_text("Name").desired_width(120.0));
            let r = ui.add(egui::TextEdit::singleline(&mut self.sharing.new_code).hint_text("Their pairing code (cmk1.…)").desired_width(230.0));
            add = ui.button("Add").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
        });
        if add {
            match pairing::normalize_code(&self.sharing.new_code) {
                Some(code) if code == self.sharing.keys.own_code() => {
                    self.sharing.new_code.clear();
                }
                Some(code) => {
                    let name = if self.sharing.new_name.trim().is_empty() { format!("Recipient {}", self.settings.contacts.len() + 1) } else { self.sharing.new_name.trim().to_string() };
                    match self.settings.contacts.iter_mut().find(|c| c.code == code) {
                        Some(c) => c.name = name,
                        None => self.settings.contacts.push(Contact { name, code, starred: false, hidden: false }),
                    }
                    self.sharing.new_name.clear();
                    self.sharing.new_code.clear();
                }
                None => {}
            }
        }
        });
        // Groups: a named set of recipients. Sending to one sends the card to every
        // member, with the group's name on it.
        row::below(ui, "pairingGroups", |ui| {
        let mut remove_group = None;
        let mut star_group = None;
        let contact_names: Vec<(String, String)> = self.contact_pairs();
        let starred_group = self.settings.starred_group.clone();
        for (k, g) in self.settings.groups.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let on = starred_group.as_deref() == Some(g.id.as_str());
                if ui.selectable_label(on, if on { "★" } else { "☆" }).on_hover_text("Send to Starred goes here").clicked() {
                    star_group = Some(k);
                }
                ui.add(egui::TextEdit::singleline(&mut g.label).char_limit(80).desired_width(180.0));
                ui.weak(format!("{} member{}", g.member_codes.len(), if g.member_codes.len() == 1 { "" } else { "s" }));
                if ui.small_button("✖").on_hover_text("Remove the group (its recipients stay)").clicked() {
                    remove_group = Some(k);
                }
            });
            ui.horizontal_wrapped(|ui| {
                ui.add_space(24.0);
                if contact_names.is_empty() {
                    ui.weak("Add recipients first.");
                }
                for (name, code) in &contact_names {
                    let mut member = g.member_codes.contains(code);
                    if ui.checkbox(&mut member, if name.is_empty() { code.as_str() } else { name.as_str() }).changed() {
                        if member {
                            g.member_codes.push(code.clone());
                        } else {
                            g.member_codes.retain(|c| c != code);
                        }
                    }
                }
            });
        }
        if let Some(k) = star_group {
            let id = self.settings.groups[k].id.clone();
            let was = self.settings.starred_group.as_deref() == Some(id.as_str());
            self.settings.starred_group = (!was).then_some(id);
            if !was {
                for c in &mut self.settings.contacts {
                    c.starred = false;
                }
            }
        }
        if let Some(k) = remove_group {
            let g = self.settings.groups.remove(k);
            if self.settings.starred_group.as_deref() == Some(g.id.as_str()) {
                self.settings.starred_group = None;
            }
        }
        let mut add_group = false;
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.sharing.new_group).hint_text("New group name").char_limit(80).desired_width(180.0));
            add_group = ui.button("Add group").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)));
        });
        if add_group && !self.sharing.new_group.trim().is_empty() {
            let mut id = format!("grp-{:x}", crate::reading::now_ms());
            while self.settings.groups.iter().any(|g| g.id == id) {
                id.push('x');
            }
            self.settings.groups.push(sh::Group { id, label: self.sharing.new_group.trim().to_string(), member_codes: Vec::new() });
            self.sharing.new_group.clear();
        }

        });
        // Blocked senders: cards and invites from these codes never show up. Codes
        // are self-declared, so this is a convenience filter, not security.
        row::below(ui, "pairingBlockedCodes", |ui| {
        let nickname = |contacts: &[Contact], code: &str| contacts.iter().find(|c| sh::normalize_code(&c.code) == code && !c.name.trim().is_empty()).map(|c| c.name.trim().to_string());
        let tail = |code: &str| format!("…{}", code.chars().rev().take(6).collect::<Vec<_>>().into_iter().rev().collect::<String>());
        if self.settings.blocked_codes.is_empty() {
            ui.label(RichText::new("No one is blocked. Paste a code, or block a recent sender below.").weak());
        }
        let mut unblock = None;
        for (k, code) in self.settings.blocked_codes.iter().enumerate() {
            let norm = sh::normalize_code(code);
            ui.horizontal(|ui| {
                ui.label(nickname(&self.settings.contacts, &norm).unwrap_or_else(|| tail(&norm)));
                ui.add(egui::Label::new(RichText::new(code).small().weak()).truncate());
                if ui.small_button("✖").on_hover_text("Unblock").clicked() {
                    unblock = Some(k);
                }
            });
        }
        if let Some(k) = unblock {
            self.settings.blocked_codes.remove(k);
        }
        let mut block_now: Option<String> = None;
        ui.horizontal(|ui| {
            let r = ui.add(egui::TextEdit::singleline(&mut self.sharing.block_code).hint_text("paste a code to block (cmk1.…)").desired_width(260.0));
            if ui.button("Block").clicked() || (r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter))) {
                block_now = Some(std::mem::take(&mut self.sharing.block_code));
            }
        });
        // Recent senders: anyone who recently sent a card or an invite, even once the
        // message is gone, can be blocked or saved as a recipient.
        ui.add_space(6.0);
        ui.label(RichText::new("Recent senders").strong());
        ui.label(RichText::new("People who recently sent you a card or an invitation.").small().weak());
        let blocked_norm: Vec<String> = self.settings.blocked_codes.iter().map(|c| sh::normalize_code(c)).collect();
        let recents: Vec<sh::RecentSender> = self.settings.recent_senders.iter().filter(|r| !blocked_norm.contains(&sh::normalize_code(&r.code))).cloned().collect();
        if recents.is_empty() {
            ui.label(RichText::new("No one yet.").weak());
        }
        let mut add_recipient: Option<(String, String)> = None;
        for r in &recents {
            let norm = sh::normalize_code(&r.code);
            let label = nickname(&self.settings.contacts, &norm).or_else(|| Some(r.name.trim().to_string()).filter(|n| !n.is_empty())).unwrap_or_else(|| tail(&norm));
            let known = self.settings.contacts.iter().any(|c| sh::normalize_code(&c.code) == norm);
            ui.horizontal(|ui| {
                ui.label(&label);
                if !known && ui.small_button("Add to recipients").clicked() {
                    add_recipient = Some((r.name.trim().to_string(), r.code.clone()));
                }
                if ui.small_button("Block").clicked() {
                    block_now = Some(r.code.clone());
                }
            });
        }
        if let Some((name, code)) = add_recipient {
            self.settings.contacts.push(Contact { name: if name.is_empty() { "Recipient".into() } else { name }, code, starred: false, hidden: false });
        }
        if let Some(code) = block_now {
            let code = sh::normalize_code(&code);
            if !code.is_empty() && !blocked_norm.contains(&code) {
                self.settings.blocked_codes.push(code);
            }
        }

        });
        let (show_t, show_d) = crate::settings_meta::meta("collabShowCursors");
        let mut show = !self.settings.hide_partner_cursors;
        if crate::chrome::setting_check(ui, &mut show, show_t, Some(show_d)).changed() {
            self.settings.hide_partner_cursors = !show;
        }
        if self.settings.receive_flash.is_empty() {
            self.settings.receive_flash = "once".into();
        }
        row::block(ui, "pairingReceiveFlash", |ui| {
            for (v, l) in [("once", "Flash once"), ("repeat", "Keep flashing"), ("off", "Off")] {
                ui.selectable_value(&mut self.settings.receive_flash, v.to_string(), l);
            }
        });
        crate::settings_rows::num(ui, "pairingPollSeconds", egui::DragValue::new(&mut self.settings.prefs.poll_secs).range(5..=3600).suffix(" s"));
        row::text(ui, "pairingRelayUrl", &mut self.settings.relay_url, "");
        row::secret(ui, "pairingRelayToken", &mut self.settings.relay_token);
    }
}
