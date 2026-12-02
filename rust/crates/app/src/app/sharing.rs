//! The Send and Receive pills, the Inbox, and their settings
//! (`send-pill-ui.ts`, `receive-pill-ui.ts`, `inbox-modal.ts`,
//! `send-to-starred.ts`, `contacts-ui.ts`). The wire side is
//! `crate::pairing`.

use std::sync::mpsc::{channel, Receiver};

use cardmirror_core::Para;
use eframe::egui::{self, Color32, Key, RichText};

use crate::pairing::{self, Contact, InboxItem, Keystore, Link, Mailbox};

use super::App;

/// The subject dialog: who it goes to, and the subject so far.
pub struct SubjectPrompt {
    targets: Vec<(String, String)>,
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
        }
    }
}

fn when(ms: u64) -> String {
    use chrono::TimeZone;
    chrono::Local.timestamp_millis_opt(ms as i64).single().map(|t| t.format("%b %-d, %-I:%M %p").to_string()).unwrap_or_default()
}

impl App {
    fn sharing_on(&self) -> bool {
        self.settings.pairing_enabled
    }

    /// Keep the mailbox connected and take in what arrived.
    pub(super) fn sharing_frame(&mut self, ctx: &egui::Context) {
        let on = self.sharing_on() && !self.settings.relay_url.trim().is_empty();
        let (url, token) = (self.settings.relay_url.clone(), self.settings.relay_token.clone());
        let keys = self.sharing.keys.clone();
        self.sharing.mailbox.ensure(on, &url, &token, &keys, ctx);
        if !on {
            self.sharing.link = Link::Off;
        }
        let mut changed = false;
        if let Some(rx) = &self.sharing.mailbox.rx {
            while let Ok(ev) = rx.try_recv() {
                match ev {
                    pairing::Event::Item(it) => {
                        if !self.sharing.inbox.iter().any(|x| x.id == it.id) {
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
        if self.settings.relay_url.trim().is_empty() {
            return self.say("Set the relay URL and token in Settings → Collaboration first.", ctx);
        }
        let Some((paras, label, kind)) = self.unit_to_send() else {
            return self.say("Put the cursor in a card (or select something) to send it.", ctx);
        };
        let inner = pairing::inner_payload(&self.sharing.keys, &self.sender_name(), &label, kind, cardmirror_core::native::slice_json(&paras), subject, None);
        self.dispatch(targets, inner, ctx);
    }

    fn sender_name(&self) -> String {
        let n = self.settings.pairing_name.trim();
        if n.is_empty() { self.settings.user_name.trim().to_string() } else { n.to_string() }
    }

    fn dispatch(&mut self, targets: Vec<(String, String)>, inner: serde_json::Value, ctx: &egui::Context) {
        let label = match targets.as_slice() {
            [(n, _)] => if n.is_empty() { "that code".to_string() } else { n.clone() },
            t => format!("{} recipients", t.len()),
        };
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

    /// Send to Starred: the starred contact, no list.
    pub(super) fn send_to_starred(&mut self, ctx: &egui::Context) {
        match self.settings.contacts.iter().find(|c| c.starred) {
            Some(c) => {
                let t = vec![(c.name.clone(), c.code.clone())];
                self.send_card(t, "", ctx);
            }
            None => self.say("Star a recipient first (Settings → Collaboration → Recipients).", ctx),
        }
    }

    /// Invite a contact into the active document's session (`room-invite`):
    /// to edit, or (`view`) to watch with the view code. The envelope
    /// carries `roomInviteFloor`'s version floor, so a build that can't
    /// join gets the update notice instead of a Join button.
    fn invite(&mut self, c: &Contact, view: bool, ctx: &egui::Context) {
        let Some(h) = self.tabs[self.active].collab.as_ref() else { return };
        let view = view || h.spectator;
        let code = if view { h.view_code() } else { h.share_code.clone() };
        let floor = if view { crate::collab::SPECTATOR_MIN_VERSION } else { crate::collab::MOVABLE_ROOMS_MIN_VERSION };
        let title = self.tabs[self.active].title.clone();
        let item = serde_json::json!({ "shareCode": code, "title": title });
        let inner = pairing::inner_payload(&self.sharing.keys, &self.sender_name(), if title.is_empty() { "Collaboration session" } else { &title }, pairing::ROOM_INVITE_ITEM_TYPE, item, "", Some(floor));
        self.dispatch(vec![(c.name.clone(), c.code.clone())], inner, ctx);
    }

    fn unread(&self) -> usize {
        self.sharing.inbox.iter().filter(|i| !i.archived && !i.read).count()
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
        let latest = self.sharing.inbox.iter().filter(|i| !i.archived && i.invite_code().is_none()).max_by_key(|i| i.received_at).map(|i| i.id.clone());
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
        let n = self.sharing.inbox.iter().filter(|i| !i.archived).count();
        let new = self.unread();
        let label = if new > 0 { format!("Receive · {n} · {new} new") } else { format!("Receive · {n}") };
        let mut text = RichText::new(label);
        if new > 0 {
            text = text.strong().color(Color32::from_rgb(0x1A, 0x7F, 0x37));
        }
        let recv = ui.button(text).on_hover_text(link_hint);
        if recv.clicked() {
            self.sharing.receive_open = !self.sharing.receive_open;
            self.sharing.send_open = false;
        }
        if self.sharing.send_open {
            let mut close = false;
            egui::Area::new(egui::Id::new("send-pill")).fixed_pos(send.rect.left_top() - egui::vec2(0.0, 8.0)).pivot(egui::Align2::LEFT_BOTTOM).show(&ctx, |ui| {
                egui::Frame::popup(ui.style()).show(ui, |ui| {
                    ui.set_min_width(300.0);
                    ui.label(RichText::new("Send the card at the cursor to…").strong());
                    let contacts: Vec<Contact> = self.settings.contacts.iter().filter(|c| !c.hidden).cloned().collect();
                    if contacts.is_empty() {
                        ui.weak("No recipients yet: add one with its pairing code.");
                    }
                    let in_session = self.tabs[self.active].collab.is_some();
                    let spectating = self.tabs[self.active].collab.as_ref().is_some_and(|h| h.spectator);
                    for c in &contacts {
                        ui.horizontal(|ui| {
                            let name = format!("{}{}", if c.starred { "★ " } else { "" }, c.name);
                            if ui.button(name).on_hover_text("Send now").clicked() {
                                self.send_card(vec![(c.name.clone(), c.code.clone())], "", &ctx);
                                close = true;
                            }
                            if ui.small_button("✏").on_hover_text("Send with a subject").clicked() {
                                self.sharing.subject = Some(SubjectPrompt { targets: vec![(c.name.clone(), c.code.clone())], subject: String::new(), custom: false, code: String::new(), picks: Vec::new() });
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
                    ui.separator();
                    ui.horizontal(|ui| {
                        if ui.button("Send custom…").on_hover_text("Several contacts, or a pasted pairing code, with a subject").clicked() {
                            let picks = vec![false; self.settings.contacts.len()];
                            self.sharing.subject = Some(SubjectPrompt { targets: Vec::new(), subject: String::new(), custom: true, code: String::new(), picks });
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
                    let mut items: Vec<&InboxItem> = self.sharing.inbox.iter().filter(|i| !i.archived).collect();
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
                                    let from = if it.sender_name.is_empty() { "Someone".to_string() } else { it.sender_name.clone() };
                                    ui.weak(format!("{from} · {}", when(it.received_at)));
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
                ui.heading(format!("Send to {}", p.targets.first().map(|t| t.0.as_str()).unwrap_or("")));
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
            self.send_card(targets, &p.subject, ctx);
        }
    }

    /// The Inbox: everything received, with a read-only view.
    fn inbox_window(&mut self, ctx: &egui::Context) {
        let Some(v) = self.sharing.inbox_view.as_mut() else { return };
        let display = self.settings.display.clone();
        let mut open = true;
        let mut act: Option<(String, u8)> = None; // 0 insert, 1 archive/unarchive, 2 delete, 3 quick card, 4 copy, 5 join
        let q = v.search.to_lowercase();
        let mut items: Vec<InboxItem> = self
            .sharing
            .inbox
            .iter()
            .filter(|i| i.archived == v.archive)
            .filter(|i| {
                q.is_empty()
                    || [i.subject.clone().unwrap_or_default(), i.sender_name.clone(), i.label.clone(), i.note.clone().unwrap_or_default(), i.paras().iter().map(|p| p.text()).collect::<Vec<_>>().join(" ")]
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
                            let r = ui.selectable_label(chosen, format!("{kind} · {title}\n{} · {}", if it.sender_name.is_empty() { "Someone" } else { &it.sender_name }, when(it.received_at)));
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
        for (k, c) in self.settings.contacts.iter_mut().enumerate() {
            ui.horizontal(|ui| {
                if ui.selectable_label(c.starred, if c.starred { "★" } else { "☆" }).on_hover_text("Send to Starred goes here").clicked() {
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
            let was = self.settings.contacts[k].starred;
            for c in &mut self.settings.contacts {
                c.starred = false;
            }
            self.settings.contacts[k].starred = !was;
        }
        if let Some(k) = remove {
            self.settings.contacts.remove(k);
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
        // Recent senders: anyone in the inbox who isn't a recipient yet.
        let mut senders: Vec<(String, String)> = Vec::new();
        for i in &self.sharing.inbox {
            if !i.sender_code.is_empty() && !self.settings.contacts.iter().any(|c| c.code == i.sender_code) && !senders.iter().any(|s| s.1 == i.sender_code) {
                senders.push((i.sender_name.clone(), i.sender_code.clone()));
            }
        }
        if !senders.is_empty() {
            ui.label(RichText::new("Recent senders").strong());
            for (name, code) in senders {
                ui.horizontal(|ui| {
                    ui.label(if name.is_empty() { "Someone".to_string() } else { name.clone() });
                    if ui.small_button("Add to recipients").clicked() {
                        self.settings.contacts.push(Contact { name: if name.is_empty() { "Recipient".into() } else { name }, code, starred: false, hidden: false });
                    }
                });
            }
        }
    }
}
