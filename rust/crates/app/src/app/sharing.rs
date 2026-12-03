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
}

#[derive(Default)]
pub struct InboxView {
    selected: Option<String>,
    archive: bool,
    search: String,
    preview: Option<(String, crate::editor::Editor)>,
    /// A message needs at least one of these tags (none = any).
    tag_filter: Vec<String>,
    /// The Tags pop-up for the selected message is open, and what is typed in it.
    tags_open: bool,
    tag_input: String,
    /// Put the cursor in the tag box (the frame the pop-up opens).
    tag_focus: bool,
}

pub struct Sharing {
    pub keys: Keystore,
    pub mailbox: Mailbox,
    pub inbox: Vec<InboxItem>,
    pub link: Link,
    pub send_open: bool,
    pub receive_open: bool,
    subject: Option<SubjectPrompt>,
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
    flash_until: f64,
    flash_repeat: bool,
    last_pulse: f64,
    /// The recent-senders ledger has been filled from the inbox as loaded.
    ledger_seeded: bool,
}

impl Default for Sharing {
    fn default() -> Self {
        Sharing {
            keys: Keystore::load_or_create(pairing::keys_path()),
            mailbox: Mailbox::default(),
            inbox: pairing::load_inbox(),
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
fn sender_label_with(contacts: &[Contact], it: &InboxItem) -> String {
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

fn when(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms as i64).single().map(|t| t.format("%b %-d, %-I:%M %p").to_string()).unwrap_or_default()
}

impl InboxView {
    /// The inbox window, opened on its Archive.
    pub fn open_archive() -> Self {
        InboxView { archive: true, ..Default::default() }
    }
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

    /// The card, section or selection at the cursor, with its label and kind.
    fn unit_to_send(&self) -> Option<(Vec<Para>, String, &'static str)> {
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
    fn send_card_via(&mut self, targets: Vec<(String, String)>, label: Option<String>, via: Option<String>, subject: &str, ctx: &egui::Context) {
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

    fn dispatch_labelled(&mut self, targets: Vec<(String, String)>, name: Option<String>, inner: serde_json::Value, ctx: &egui::Context) {
        let label = name.unwrap_or_else(|| match targets.as_slice() {
            [(n, _)] => if n.is_empty() { "that code".to_string() } else { n.clone() },
            t => format!("{} recipients", t.len()),
        });
        let relay = self.relay(None);
        let codes: Vec<String> = targets.into_iter().map(|t| t.1).collect();
        let (tx, rx) = channel();
        let c = ctx.clone();
        std::thread::spawn(move || {
            let r = pairing::send(&relay, &codes, &inner);
            let _ = tx.send(pairing::outcome_text(&label, r));
            c.request_repaint();
        });
        self.sharing.sends.push(rx);
    }

    /// The recipients as (name, code).
    fn contact_pairs(&self) -> Vec<(String, String)> {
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
    fn is_blocked(&self, it: &InboxItem) -> bool {
        sh::is_blocked(&it.sender_code, &self.settings.blocked_codes)
    }

    /// Who a message is from: your name for them, else the name they gave, else
    /// the end of their code; with the group it came through (`resolveSender`).
    fn sender_label(&self, it: &InboxItem) -> String {
        sender_label_with(&self.settings.contacts, it)
    }

    /// A section dragged from the outline and dropped on a recipient or group.
    fn send_section(&mut self, src: (usize, usize), t: sh::Target, ctx: &egui::Context) {
        let Some(tab) = self.tabs.get(src.0) else { return };
        let doc = &tab.editor.doc;
        if src.1 >= doc.paras.len() {
            return;
        }
        let paras = doc.paras[doc.section_range(src.1)].to_vec();
        let (label, kind) = crate::dropzone::label_for(&paras);
        self.send_paras(&paras, &label, kind, t.recipients, Some(t.label), t.via, "", ctx);
    }

    /// Invite a contact into the active document's session (`room-invite`):
    /// to edit, or (`view`) to watch with the view code. The envelope
    /// carries `roomInviteFloor`'s version floor, so a build that can't
    /// join gets the update notice instead of a Join button.
    fn invite(&mut self, c: &Contact, view: bool, ctx: &egui::Context) {
        self.invite_to(vec![(c.name.clone(), c.code.clone())], view, ctx);
    }

    fn invite_to(&mut self, to: Vec<(String, String)>, view: bool, ctx: &egui::Context) {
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
            Some(id) => self.sharing.inbox_view = Some(InboxView { selected: Some(id), ..Default::default() }),
            None => self.say("Nothing received yet.", ctx),
        }
    }

    fn unread(&self) -> usize {
        self.sharing.inbox.iter().filter(|i| !i.archived && !i.read && !self.is_blocked(i)).count()
    }

    fn insert_item(&mut self, id: &str, at_end: bool) {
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

    /// The Send and Receive pills in the bottom bar.
    pub(super) fn sharing_pills(&mut self, ui: &mut egui::Ui) {
        if !self.sharing_on() {
            return;
        }
        let ctx = ui.ctx().clone();
        ui.separator();
        let link_hint = match &self.sharing.link {
            Link::Off => "Card sharing is off: set the relay in Settings → Collaboration".to_string(),
            Link::Connecting => "Connecting to the relay…".into(),
            Link::Live => "Connected: cards arrive as they're sent".into(),
            Link::Polling => "Connected (checking every 30 seconds)".into(),
            Link::Error(e) => format!("Not connected: {e}"),
        };
        let send = ui.button("Send ▴").on_hover_text("Send the card at the cursor to a recipient");
        if send.clicked() {
            self.sharing.send_open = !self.sharing.send_open;
            self.sharing.receive_open = false;
        }
        let n = self.sharing.inbox.iter().filter(|i| !i.archived && !self.is_blocked(i)).count();
        let new = self.unread();
        let label = if new > 0 { format!("Receive · {n} · {new} new") } else { format!("Receive · {n}") };
        let mut text = RichText::new(label);
        if new > 0 {
            text = text.strong().color(Color32::from_rgb(0x1A, 0x7F, 0x37));
        }
        // The flash: one green pulse when a card arrives, or (keep flashing) a
        // pulse every 10 s until the pill is opened or nothing is unread.
        let now = ui.input(|i| i.time);
        if self.sharing.flash_repeat {
            if new == 0 || self.sharing.receive_open || self.settings.receive_flash != "repeat" {
                self.sharing.flash_repeat = false;
            } else if now - self.sharing.last_pulse >= 10.0 {
                self.sharing.last_pulse = now;
                self.sharing.flash_until = now + 0.7;
            }
            if self.sharing.flash_repeat {
                ui.ctx().request_repaint_after(std::time::Duration::from_millis(1000));
            }
        }
        let lit = now < self.sharing.flash_until;
        let mut button = egui::Button::new(text);
        if lit {
            button = button.fill(Color32::from_rgba_unmultiplied(0x1A, 0x7F, 0x37, 110));
            ui.ctx().request_repaint_after(std::time::Duration::from_millis(100));
        }
        let recv = ui.add(button).on_hover_text(link_hint);
        if recv.clicked() {
            self.sharing.receive_open = !self.sharing.receive_open;
            self.sharing.send_open = false;
            self.sharing.flash_repeat = false;
        }
        // Dragging a section out of the outline opens the Send list, and a drop
        // on a recipient or group sends it.
        let dragging = egui::DragAndDrop::has_payload_of_type::<(usize, usize)>(&ctx);
        if self.sharing.send_open || dragging {
            let mut close = false;
            egui::Area::new(egui::Id::new("send-pill")).fixed_pos(send.rect.left_top() - egui::vec2(0.0, 8.0)).pivot(egui::Align2::LEFT_BOTTOM).show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(300.0);
                    ui.label(RichText::new(if dragging { "Drop the section on a recipient to send it" } else { "Send the card at the cursor to…" }).strong());
                    let contacts: Vec<Contact> = self.settings.contacts.iter().filter(|c| !c.hidden).cloned().collect();
                    let pairs = self.contact_pairs();
                    let groups: Vec<(sh::Group, sh::Target)> = self.settings.groups.iter().map(|g| (g.clone(), sh::group_target(g, &pairs))).filter(|(_, t)| !t.recipients.is_empty()).collect();
                    if contacts.is_empty() && groups.is_empty() {
                        ui.weak("No recipients yet: add one with its pairing code.");
                    }
                    let mut dropped: Option<((usize, usize), sh::Target)> = None;
                    let in_session = self.tabs[self.active].collab.is_some();
                    let spectating = self.tabs[self.active].collab.as_ref().is_some_and(|h| h.spectator);
                    for c in &contacts {
                        ui.horizontal(|ui| {
                            let name = format!("{}{}", if c.starred && self.settings.starred_group.is_none() { "★ " } else { "" }, c.name);
                            let r = ui.button(name).on_hover_text("Send now");
                            if r.clicked() {
                                self.send_card(vec![(c.name.clone(), c.code.clone())], "", &ctx);
                                close = true;
                            }
                            if let Some(src) = r.dnd_release_payload::<(usize, usize)>() {
                                dropped = Some((*src, sh::Target { recipients: vec![(c.name.clone(), c.code.clone())], label: c.name.clone(), via: None }));
                            }
                            if ui.small_button("✏").on_hover_text("Send with a subject").clicked() {
                                self.sharing.subject = Some(SubjectPrompt { targets: vec![(c.name.clone(), c.code.clone())], label: None, via: None, subject: String::new(), custom: false, code: String::new(), picks: Vec::new() });
                                close = true;
                            }
                            if in_session && !spectating && ui.small_button("Invite").on_hover_text("Invite to collaborate on this document").clicked() {
                                self.invite(c, false, &ctx);
                                close = true;
                            }
                            if in_session && ui.small_button("Spectate").on_hover_text("Invite to spectate: they watch every edit live, without editing").clicked() {
                                self.invite(c, true, &ctx);
                                close = true;
                            }
                        });
                    }
                    if !groups.is_empty() {
                        ui.separator();
                        ui.label(RichText::new("Groups").small().weak());
                        for (g, t) in &groups {
                            ui.horizontal(|ui| {
                                let starred = self.settings.starred_group.as_deref() == Some(g.id.as_str());
                                let r = ui.button(format!("{}{}  ({})", if starred { "★ " } else { "" }, g.label, t.recipients.len())).on_hover_text(format!("Send now to {} recipient{}", t.recipients.len(), if t.recipients.len() == 1 { "" } else { "s" }));
                                if r.clicked() {
                                    self.send_card_via(t.recipients.clone(), Some(t.label.clone()), t.via.clone(), "", &ctx);
                                    close = true;
                                }
                                if let Some(src) = r.dnd_release_payload::<(usize, usize)>() {
                                    dropped = Some((*src, t.clone()));
                                }
                                if ui.small_button("✏").on_hover_text("Send with a subject").clicked() {
                                    self.sharing.subject = Some(SubjectPrompt { targets: t.recipients.clone(), label: Some(t.label.clone()), via: t.via.clone(), subject: String::new(), custom: false, code: String::new(), picks: Vec::new() });
                                    close = true;
                                }
                                if in_session && !spectating && ui.small_button("Invite").on_hover_text("Invite every member to collaborate on this document").clicked() {
                                    for (name, code) in &t.recipients {
                                        self.invite(&Contact { name: name.clone(), code: code.clone(), starred: false, hidden: false }, false, &ctx);
                                    }
                                    close = true;
                                }
                                if in_session && ui.small_button("Spectate").on_hover_text("Invite every member to spectate").clicked() {
                                    for (name, code) in &t.recipients {
                                        self.invite(&Contact { name: name.clone(), code: code.clone(), starred: false, hidden: false }, true, &ctx);
                                    }
                                    close = true;
                                }
                            });
                        }
                    }
                    if let Some((src, target)) = dropped {
                        self.send_section(src, target, &ctx);
                        close = true;
                    }
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Send custom…").on_hover_text("Several contacts, or a pasted pairing code, with a subject").clicked() {
                            let picks = vec![false; self.settings.contacts.len()];
                            self.sharing.subject = Some(SubjectPrompt { targets: Vec::new(), label: None, via: None, subject: String::new(), custom: true, code: String::new(), picks });
                            close = true;
                        }
                        if !in_session && ui.button("Start session").clicked() {
                            self.start_session(&ctx);
                            close = true;
                        }
                        if ui.button("Recipients…").clicked() {
                            self.show_settings = true;
                            self.settings_jump = Some("Collaboration");
                            close = true;
                        }
                    });
                });
            });
            if close || ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.sharing.send_open = false;
            }
        }
        if self.sharing.receive_open {
            let mut action: Option<(String, u8)> = None; // 0 insert, 1 append, 2 preview, 3 archive, 4 delete, 5 join
            let mut clear = false;
            let mut open_inbox = false;
            egui::Area::new(egui::Id::new("receive-pill")).fixed_pos(recv.rect.left_top() - egui::vec2(0.0, 8.0)).pivot(egui::Align2::LEFT_BOTTOM).show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(380.0);
                    let mut items: Vec<&InboxItem> = self.sharing.inbox.iter().filter(|i| !i.archived && !self.is_blocked(i)).collect();
                    items.sort_by(|a, b| b.received_at.cmp(&a.received_at));
                    if items.is_empty() {
                        ui.weak("Nothing received yet. Cards sent to you arrive here.");
                    }
                    egui::ScrollArea::vertical().max_height(360.0).show(ui, |ui| {
                        for it in items {
                            ui.horizontal(|ui| {
                                ui.vertical(|ui| {
                                    if let Some(s) = &it.subject {
                                        ui.label(RichText::new(s).strong());
                                    }
                                    let mut t = RichText::new(&it.label);
                                    if !it.read {
                                        t = t.strong();
                                    }
                                    if it.invite_code().is_some() {
                                        ui.label(t);
                                    } else {
                                        let r = ui.add(egui::Label::new(t).sense(egui::Sense::click())).on_hover_text("Click: insert at the cursor · Alt+click: at the end");
                                        if r.clicked() {
                                            let alt = ui.input(|i| i.modifiers.alt);
                                            action = Some((it.id.clone(), if alt { 1 } else { 0 }));
                                        }
                                    }
                                    let tags = if it.tags.is_empty() { String::new() } else { format!(" · {}", it.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ")) };
                                    ui.weak(format!("{} · {}{tags}", self.sender_label(it), when(it.received_at)));
                                });
                                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                    if ui.small_button("🗑").on_hover_text("Delete").clicked() {
                                        action = Some((it.id.clone(), 4));
                                    }
                                    if ui.small_button("Archive").clicked() {
                                        action = Some((it.id.clone(), 3));
                                    }
                                    if let Some(code) = it.invite_code() {
                                        let label = if code.starts_with("cmview1.") { "Watch" } else { "Join" };
                                        if ui.small_button(label).clicked() {
                                            action = Some((it.id.clone(), 5));
                                        }
                                    } else if ui.small_button("Preview").clicked() {
                                        action = Some((it.id.clone(), 2));
                                    }
                                });
                            });
                            ui.separator();
                        }
                    });
                    ui.horizontal(|ui| {
                        clear = ui.button("Clear").on_hover_text("Empty the inbox (archived items stay)").clicked();
                        open_inbox = ui.button("Inbox").clicked();
                    });
                });
            });
            if ctx.input(|i| i.key_pressed(Key::Escape)) {
                self.sharing.receive_open = false;
            }
            if clear {
                self.sharing.inbox.retain(|i| i.archived);
                pairing::save_inbox(&self.sharing.inbox);
            }
            if open_inbox {
                self.sharing.inbox_view = Some(InboxView::default());
                self.sharing.receive_open = false;
            }
            if let Some((id, a)) = action {
                match a {
                    0 | 1 => self.insert_item(&id, a == 1),
                    2 => {
                        self.sharing.inbox_view = Some(InboxView { selected: Some(id), ..Default::default() });
                        self.sharing.receive_open = false;
                    }
                    3 | 4 => {
                        if a == 3 {
                            if let Some(i) = self.sharing.inbox.iter_mut().find(|i| i.id == id) {
                                i.archived = true;
                            }
                        } else {
                            self.sharing.inbox.retain(|i| i.id != id);
                        }
                        pairing::save_inbox(&self.sharing.inbox);
                    }
                    _ => {
                        if let Some(code) = self.sharing.inbox.iter().find(|i| i.id == id).and_then(|i| i.invite_code()) {
                            self.sharing.receive_open = false;
                            self.join_session(&code, &ctx);
                        }
                    }
                }
            }
        }
    }

    fn subject_window(&mut self, ctx: &egui::Context) {
        let Some(p) = self.sharing.subject.as_mut() else { return };
        let mut go = false;
        let mut cancel = false;
        let contacts = self.settings.contacts.clone();
        egui::Modal::new(egui::Id::new("send-subject")).show(ctx, |ui| {
            ui.set_max_width(420.0);
            if p.custom {
                ui.heading("Send custom");
                for (k, c) in contacts.iter().enumerate() {
                    if let Some(pk) = p.picks.get_mut(k) {
                        ui.checkbox(pk, &c.name);
                    }
                }
                ui.label("Or a pairing code (a one-off send; nothing is saved):");
                ui.add(egui::TextEdit::singleline(&mut p.code).hint_text("cmk1.…").desired_width(400.0));
            } else {
                ui.heading(format!("Send to {}", p.label.as_deref().unwrap_or_else(|| p.targets.first().map(|t| t.0.as_str()).unwrap_or(""))));
            }
            ui.label("Subject (optional):");
            let r = ui.add(egui::TextEdit::singleline(&mut p.subject).char_limit(pairing::SUBJECT_MAX).desired_width(400.0));
            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) {
                go = true;
            }
            let s = pairing::clean_subject(&p.subject);
            ui.weak(if s.is_empty() { "They'll see the card's name.".to_string() } else { format!("They'll see “{s}” above the card's name.") });
            ui.horizontal(|ui| {
                go |= ui.button("Send").clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if cancel || ctx.input(|i| i.key_pressed(Key::Escape)) {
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
            self.send_card_via(targets, p.label.clone(), p.via.clone(), &p.subject, ctx);
        }
    }

    /// The Inbox: everything received, with a read-only view.
    fn inbox_window(&mut self, ctx: &egui::Context) {
        let Some(v) = self.sharing.inbox_view.as_mut() else { return };
        let display = self.settings.display.clone();
        let blocked = self.settings.blocked_codes.clone();
        let contacts_now = self.settings.contacts.clone();
        let all_tags = sh::all_tags(self.sharing.inbox.iter().map(|i| i.tags.as_slice()));
        let mut tag_edit: Option<(String, Vec<String>)> = None;
        let mut open = true;
        let mut act: Option<(String, u8)> = None; // 0 insert, 1 archive/unarchive, 2 delete, 3 quick card, 4 copy, 5 join
        let q = v.search.to_lowercase();
        let mut items: Vec<InboxItem> = self
            .sharing
            .inbox
            .iter()
            .filter(|i| i.archived == v.archive)
            .filter(|i| !sh::is_blocked(&i.sender_code, &blocked))
            .filter(|i| sh::passes_tag_filter(&i.tags, &v.tag_filter))
            .filter(|i| {
                q.is_empty()
                    || [i.subject.clone().unwrap_or_default(), i.sender_name.clone(), i.label.clone(), i.note.clone().unwrap_or_default(), i.tags.join(" "), i.paras().iter().map(|p| p.text()).collect::<Vec<_>>().join(" ")]
                        .iter()
                        .any(|f| f.to_lowercase().contains(&q))
            })
            .cloned()
            .collect();
        items.sort_by(|a, b| b.received_at.cmp(&a.received_at));
        if v.selected.is_none() {
            v.selected = items.first().map(|i| i.id.clone());
        }
        // Arrow keys move through the list.
        let pos = items.iter().position(|i| Some(&i.id) == v.selected.as_ref());
        if let Some(p) = pos {
            if ctx.input(|i| i.key_pressed(Key::ArrowDown)) && p + 1 < items.len() {
                v.selected = Some(items[p + 1].id.clone());
            } else if ctx.input(|i| i.key_pressed(Key::ArrowUp)) && p > 0 {
                v.selected = Some(items[p - 1].id.clone());
            }
        }
        let sel = v.selected.clone();
        if v.preview.as_ref().map(|p| &p.0) != sel.as_ref() {
            v.preview = sel.as_ref().and_then(|id| items.iter().find(|i| &i.id == id)).filter(|i| i.invite_code().is_none()).map(|i| {
                let mut e = crate::editor::Editor::new(cardmirror_core::Doc::new(i.paras()), egui::Id::new(("inbox-view", i.id.clone())));
                e.read_only = true;
                e.request_focus = false;
                (i.id.clone(), e)
            });
        }
        let mut edits: Option<(String, String, String)> = None; // id, subject, note
        egui::Window::new("Inbox").default_size([1000.0, 640.0]).collapsible(false).open(&mut open).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.add(egui::TextEdit::singleline(&mut v.search).hint_text("Search the inbox…").desired_width(260.0));
                if ui.selectable_label(!v.archive, "Inbox").clicked() {
                    v.archive = false;
                    v.selected = None;
                }
                if ui.selectable_label(v.archive, "Archive").clicked() {
                    v.archive = true;
                    v.selected = None;
                }
                // Keep messages with at least one of the ticked tags.
                let label = if v.tag_filter.is_empty() { "Tags".to_string() } else { format!("Tags ({})", v.tag_filter.len()) };
                ui.menu_button(label, |ui| {
                    if all_tags.is_empty() {
                        ui.weak("No tags yet.");
                    }
                    for t in &all_tags {
                        let mut on = v.tag_filter.iter().any(|f| f.to_lowercase() == t.to_lowercase());
                        if ui.checkbox(&mut on, t).changed() {
                            v.tag_filter = sh::toggle_tag(&v.tag_filter, t);
                        }
                    }
                    if !v.tag_filter.is_empty() && ui.button("Clear").clicked() {
                        v.tag_filter.clear();
                    }
                });
            });
            ui.separator();
            let h = ui.available_height() - 8.0;
            ui.horizontal_top(|ui| {
                ui.vertical(|ui| {
                    ui.set_width(300.0);
                    egui::ScrollArea::vertical().id_salt("inbox-list").max_height(h).auto_shrink([false, false]).show(ui, |ui| {
                        if items.is_empty() {
                            ui.weak(if v.archive { "Nothing archived." } else { "Nothing here yet." });
                        }
                        for it in &items {
                            let chosen = Some(&it.id) == v.selected.as_ref();
                            let title = it.subject.clone().unwrap_or_else(|| it.label.clone());
                            let kind = if it.invite_code().is_some() { "INVITE" } else { "CARD" };
                            let tags = if it.tags.is_empty() { String::new() } else { format!("\n{}", it.tags.iter().map(|t| format!("#{t}")).collect::<Vec<_>>().join(" ")) };
                            let r = ui.selectable_label(chosen, format!("{kind} · {title}\n{} · {}{tags}", sender_label_with(&contacts_now, it), when(it.received_at)));
                            if r.clicked() {
                                v.selected = Some(it.id.clone());
                            }
                        }
                    });
                });
                ui.separator();
                ui.vertical(|ui| {
                    let Some(it) = sel.as_ref().and_then(|id| items.iter().find(|i| &i.id == id)) else {
                        ui.weak("Select a message.");
                        return;
                    };
                    let mut subject = it.subject.clone().unwrap_or_default();
                    let mut note = it.note.clone().unwrap_or_default();
                    ui.horizontal(|ui| {
                        ui.label("Subject");
                        if ui.add(egui::TextEdit::singleline(&mut subject).hint_text(&it.label).desired_width(360.0)).changed() {
                            edits = Some((it.id.clone(), subject.clone(), note.clone()));
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        ui.weak(format!("{} · {}", sender_label_with(&contacts_now, it), when(it.received_at)));
                        if ui.small_button(if it.tags.is_empty() { "Tags".to_string() } else { format!("Tags {}", it.tags.len()) }).on_hover_text("Tag this message").clicked() {
                            v.tags_open = !v.tags_open;
                            v.tag_input.clear();
                            v.tag_focus = true;
                        }
                        for t in &it.tags {
                            ui.label(RichText::new(format!("#{t}")).small().strong());
                        }
                    });
                    ui.horizontal_wrapped(|ui| {
                        if let Some(code) = it.invite_code() {
                            if ui.button(if code.starts_with("cmview1.") { "Watch" } else { "Join" }).clicked() {
                                act = Some((it.id.clone(), 5));
                            }
                        } else {
                            if ui.button("Insert at cursor").clicked() {
                                act = Some((it.id.clone(), 0));
                            }
                            if ui.button("Make quick card").clicked() {
                                act = Some((it.id.clone(), 3));
                            }
                            if ui.button("Copy to clipboard").clicked() {
                                act = Some((it.id.clone(), 4));
                            }
                        }
                        if ui.button(if it.archived { "Move to inbox" } else { "Archive" }).clicked() {
                            act = Some((it.id.clone(), 1));
                        }
                        if ui.button("Delete").clicked() {
                            act = Some((it.id.clone(), 2));
                        }
                    });
                    ui.separator();
                    if let Some((_, e)) = v.preview.as_mut() {
                        ui.allocate_ui(egui::vec2(ui.available_width(), (h - 140.0).max(120.0)), |ui| {
                            let mut scratch = crate::editor::RichClipboard::default();
                            e.ui(ui, &display, &mut scratch);
                        });
                    } else {
                        ui.label(format!("An invitation to “{}”.", it.label));
                    }
                    ui.label("Note (only on this computer)");
                    if ui.add(egui::TextEdit::multiline(&mut note).desired_rows(2).desired_width(f32::INFINITY)).changed() {
                        edits = Some((it.id.clone(), subject, note));
                    }
                });
            });
        });
        // The Tags pop-up: a box to find or create a tag, and every tag in use as a
        // tick-list. Ticking applies at once.
        if let Some(v) = self.sharing.inbox_view.as_mut() {
            if v.tags_open {
                match sel.as_ref().and_then(|id| items.iter().find(|i| &i.id == id)) {
                    None => v.tags_open = false,
                    Some(it) => {
                        let mut open_t = true;
                        egui::Window::new("Tags").open(&mut open_t).collapsible(false).resizable(false).show(ctx, |ui| {
                            let r = ui.add(egui::TextEdit::singleline(&mut v.tag_input).hint_text("Find or create a tag…").char_limit(sh::TAG_MAX_LEN).desired_width(240.0));
                            if std::mem::take(&mut v.tag_focus) {
                                r.request_focus();
                            }
                            let typed = sh::clean_tag(&v.tag_input);
                            let q = typed.to_lowercase();
                            let exact = all_tags.iter().any(|t| t.to_lowercase() == q);
                            if !typed.is_empty() && !exact && ui.button(format!("Create “{typed}”")).clicked() {
                                tag_edit = Some((it.id.clone(), sh::toggle_tag(&it.tags, &typed)));
                                v.tag_input.clear();
                            }
                            let matches: Vec<&String> = all_tags.iter().filter(|t| t.to_lowercase().contains(&q)).collect();
                            for t in &matches {
                                let mut on = it.tags.iter().any(|x| x.to_lowercase() == t.to_lowercase());
                                if ui.checkbox(&mut on, t.as_str()).changed() {
                                    tag_edit = Some((it.id.clone(), sh::toggle_tag(&it.tags, t)));
                                }
                            }
                            if matches.is_empty() && typed.is_empty() {
                                ui.weak("No tags yet. Type one to create it.");
                            }
                            // Enter takes the first row: create what was typed, or tick / untick the first match.
                            if r.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !typed.is_empty() {
                                let tag = all_tags.iter().find(|t| t.to_lowercase() == q).cloned().unwrap_or_else(|| typed.clone());
                                tag_edit = Some((it.id.clone(), sh::toggle_tag(&it.tags, &tag)));
                                v.tag_input.clear();
                            }
                        });
                        if !open_t {
                            v.tags_open = false;
                        }
                    }
                }
            }
        }
        if let Some((id, tags)) = tag_edit {
            if let Some(i) = self.sharing.inbox.iter_mut().find(|i| i.id == id) {
                i.tags = sh::clean_tags(&tags);
            }
            pairing::save_inbox(&self.sharing.inbox);
        }
        if let Some((id, subject, note)) = edits {
            if let Some(i) = self.sharing.inbox.iter_mut().find(|i| i.id == id) {
                let s = pairing::clean_subject(&subject);
                i.subject = (!s.is_empty()).then_some(s);
                i.note = (!note.trim().is_empty()).then_some(note);
            }
            pairing::save_inbox(&self.sharing.inbox);
        }
        // Selecting a message marks it read.
        if let Some(id) = &sel {
            if let Some(i) = self.sharing.inbox.iter_mut().find(|i| &i.id == id && !i.read) {
                i.read = true;
                pairing::save_inbox(&self.sharing.inbox);
            }
        }
        if let Some((id, a)) = act {
            match a {
                0 => {
                    self.insert_item(&id, false);
                    self.sharing.inbox_view = None;
                    return;
                }
                1 => {
                    if let Some(i) = self.sharing.inbox.iter_mut().find(|i| i.id == id) {
                        i.archived = !i.archived;
                    }
                    if let Some(v) = self.sharing.inbox_view.as_mut() {
                        v.selected = None;
                    }
                }
                2 => {
                    self.sharing.inbox.retain(|i| i.id != id);
                    if let Some(v) = self.sharing.inbox_view.as_mut() {
                        v.selected = None;
                    }
                }
                3 => {
                    if let Some(i) = self.sharing.inbox.iter().find(|i| i.id == id).cloned() {
                        let paras = i.paras();
                        let name = i.subject.clone().unwrap_or_else(|| i.label.clone());
                        let card = crate::quick_cards::QuickCard::new(&name, i.tags.clone(), &paras, "", i.note.as_deref().unwrap_or(""));
                        self.qc.update(|cards| cards.push(card));
                        self.sharing.inbox_view = None;
                        self.qc_manage = true;
                        self.say(format!("Made quick card “{name}”"), ctx);
                    }
                }
                4 => {
                    if let Some(i) = self.sharing.inbox.iter().find(|i| i.id == id) {
                        let paras = i.paras();
                        let text = paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n");
                        self.clipboard = crate::editor::RichClipboard { text, paras, html: None, threads: Vec::new() };
                        crate::clip::publish(ctx, &self.clipboard, &self.settings.display);
                        self.say("Copied", ctx);
                    }
                }
                _ => {
                    if let Some(code) = self.sharing.inbox.iter().find(|i| i.id == id).and_then(|i| i.invite_code()) {
                        self.sharing.inbox_view = None;
                        self.join_session(&code, ctx);
                    }
                }
            }
            pairing::save_inbox(&self.sharing.inbox);
        }
        if !open || ctx.input(|i| i.key_pressed(Key::Escape)) {
            self.sharing.inbox_view = None;
        }
    }

    /// Settings → Collaboration: turning sharing on, your code, recipients.
    pub(super) fn sharing_settings(&mut self, ui: &mut egui::Ui) {
        ui.checkbox(&mut self.settings.pairing_enabled, "Enable collaboration (card sharing: the Send and Receive pills)");
        if !self.settings.pairing_enabled {
            return;
        }
        ui.horizontal(|ui| {
            ui.label("Your display name");
            ui.add(egui::TextEdit::singleline(&mut self.settings.pairing_name).hint_text("shown on cards you send").desired_width(220.0));
        });
        let code = self.sharing.keys.own_code();
        ui.label("Your pairing code (share it with anyone who should be able to send you cards):");
        ui.horizontal(|ui| {
            ui.add(egui::TextEdit::singleline(&mut code.as_str()).desired_width(330.0));
            if ui.button("Copy").clicked() {
                ui.ctx().copy_text(code.clone());
            }
            if ui.button("Regenerate").on_hover_text("A new code: anyone using the old one can no longer send to you").clicked() {
                self.sharing.keys.regenerate();
            }
        });
        ui.label(RichText::new("Recipients").strong());
        let mut remove = None;
        let mut star = None;
        let group_starred = self.settings.starred_group.is_some();
        for (k, c) in self.settings.contacts.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                let on = c.starred && !group_starred;
                if ui.selectable_label(on, if on { "★" } else { "☆" }).on_hover_text("Send to Starred goes here").clicked() {
                    star = Some(k);
                }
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
        // Groups: a named set of recipients. Sending to one sends the card to every
        // member, with the group's name on it.
        ui.add_space(6.0);
        ui.label(RichText::new("Groups").strong());
        ui.label(RichText::new("Sending to a group sends the card to every member, with the group's name on it.").small().weak());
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

        // Blocked senders: cards and invites from these codes never show up. Codes
        // are self-declared, so this is a convenience filter, not security.
        ui.add_space(6.0);
        ui.label(RichText::new("Blocked senders").strong());
        ui.label(RichText::new("Cards and invitations from these codes are dropped from your inbox. Codes are self-declared, so this is a convenience, not security.").small().weak());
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

        // How the Receive pill flashes when a card arrives.
        ui.add_space(6.0);
        ui.horizontal(|ui| {
            ui.label("When a card arrives, the Receive pill");
            let cur = if self.settings.receive_flash.is_empty() { "once" } else { self.settings.receive_flash.as_str() }.to_string();
            let name = |v: &str| match v {
                "off" => "doesn't flash",
                "repeat" => "keeps flashing until opened",
                _ => "flashes once",
            };
            egui::ComboBox::from_id_salt("receive-flash").selected_text(name(&cur)).show_ui(ui, |ui| {
                for v in ["once", "off", "repeat"] {
                    if ui.selectable_label(cur == v, name(v)).clicked() {
                        self.settings.receive_flash = v.to_string();
                    }
                }
            });
        });
    }
}
