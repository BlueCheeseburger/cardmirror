//! The Inbox (`pairing/inbox-modal.ts`): everything received, in two lists
//! (Inbox and Archive), with the open message's page, tags and notes.

use std::collections::HashSet;

use cardmirror_core::sharing as sh;
use eframe::egui::{self, Align, Color32, Key, Layout, Margin, RichText};

use super::sharing::sender_label_with;
use super::App;
use crate::chrome::{self, bold};
use crate::dlg::{self, Look, MailRow};
use crate::pairing::{self, InboxItem};

const WHEN: [&str; 4] = ["Any time", "Today", "This week", "This month"];

#[derive(Default)]
pub struct InboxView {
    selected: Option<String>,
    archive: bool,
    search: String,
    preview: Option<(String, crate::editor::Editor)>,
    /// A message needs at least one of these tags (none = any).
    tag_filter: Vec<String>,
    /// And comes from one of these senders (none = any), this recently.
    senders: Vec<String>,
    recency: usize,
    tag_input: String,
    ticked: HashSet<String>,
    read_mode: bool,
    /// Blocking this sender is being asked about: code, name, messages.
    block: Option<(String, String, usize)>,
}

impl InboxView {
    /// The inbox window, opened on one message.
    pub fn open_at(id: String) -> Self {
        InboxView { selected: Some(id), ..Default::default() }
    }

    /// The inbox window, opened on its Archive.
    pub fn open_archive() -> Self {
        InboxView { archive: true, ..Default::default() }
    }
}

/// Whether something received at `ms` passes the date filter.
fn recent(ms: u64, recency: usize) -> bool {
    let now = crate::reading::now_ms() as u64;
    let day = 86_400_000;
    match recency {
        1 => {
            use chrono::TimeZone;
            let d = |ms: u64| chrono::Local.timestamp_millis_opt(ms as i64).single().map(|t| t.date_naive());
            d(ms) == d(now)
        }
        2 => now.saturating_sub(ms) <= 7 * day,
        3 => now.saturating_sub(ms) <= 30 * day,
        _ => true,
    }
}

/// What a row says: a card's name, or what an invitation asks.
fn row_label(it: &InboxItem) -> String {
    if let Some(t) = timer(it) {
        return if t.from.is_empty() { "Shared a timer with you".into() } else { format!("{} shared a timer with you", t.from) };
    }
    match it.invite_code() {
        Some(c) => invite_label(&c, &it.label),
        None => it.label.clone(),
    }
}

fn timer(it: &InboxItem) -> Option<crate::sharedtimer::Invite> {
    crate::sharedtimer::parse_invite(&it.item_type, &it.slice_json)
}

/// What an invitation's row says.
fn invite_label(code: &str, title: &str) -> String {
    match (code.starts_with("cmview1."), title.trim().is_empty()) {
        (true, false) => format!("Invited you to watch \u{201c}{title}\u{201d}"),
        (true, true) => "Invited you to watch a collaboration session".into(),
        (false, false) => format!("Invited you to collaborate on \u{201c}{title}\u{201d}"),
        (false, true) => "Invited you to a collaboration session".into(),
    }
}

enum Act {
    Insert(String),
    Archive(Vec<String>, bool),
    Delete(Vec<String>),
    QuickCard(String),
    Copy(String),
    Speech(String),
    Shelf(String),
    Join(String),
    Tags(String, Vec<String>),
}

impl App {
    /// The Inbox: everything received, with a read-only view.
    pub(super) fn inbox_window(&mut self, ctx: &egui::Context) {
        let Some(mut v) = self.sharing.inbox_view.take() else { return };
        let display = self.settings.display.clone();
        let paper = display.palette().page;
        let contacts = self.settings.contacts.clone();
        let all: Vec<InboxItem> = self.sharing.inbox.iter().filter(|i| !sh::is_blocked(&i.sender_code, &self.settings.blocked_codes)).cloned().collect();
        let all_tags = sh::all_tags(self.sharing.inbox.iter().map(|i| i.tags.as_slice()));
        let (n_inbox, n_archive) = (all.iter().filter(|i| !i.archived).count(), all.iter().filter(|i| i.archived).count());
        let mut act: Option<Act> = None;
        let q = v.search.trim().to_lowercase();
        let filters = v.tag_filter.len() + v.senders.len() + usize::from(v.recency > 0);
        // What's listed; a search looks through both lists.
        let mut items: Vec<(InboxItem, Option<String>)> = Vec::new();
        for i in &all {
            if (q.is_empty() && i.archived != v.archive) || !sh::passes_tag_filter(&i.tags, &v.tag_filter) || !recent(i.received_at, v.recency) || (!v.senders.is_empty() && !v.senders.contains(&i.sender_code)) {
                continue;
            }
            let mut snippet = None;
            if !q.is_empty() {
                let shown = [i.subject.clone().unwrap_or_default(), sender_label_with(&contacts, i), i.sender_name.clone(), i.label.clone(), i.tags.join(" ")];
                if !shown.iter().any(|f| f.to_lowercase().contains(&q)) {
                    let body = i.paras().iter().map(|p| p.text()).collect::<Vec<_>>().join(" ");
                    let Some(hit) = [body, i.note.clone().unwrap_or_default()].into_iter().find(|f| f.to_lowercase().contains(&q)) else { continue };
                    snippet = Some(crate::quick_cards::around(&hit, &q));
                }
            }
            items.push((i.clone(), snippet));
        }
        items.sort_by(|a, b| a.0.archived.cmp(&b.0.archived).then(b.0.received_at.cmp(&a.0.received_at)));
        v.ticked.retain(|id| items.iter().any(|i| &i.0.id == id));
        if v.selected.as_ref().is_none_or(|id| !items.iter().any(|i| &i.0.id == id)) {
            v.selected = items.first().map(|i| i.0.id.clone());
        }
        // Arrow keys move through the list, except while a box has them.
        let typing = ctx.memory(|m| m.focused()).is_some_and(|f| f != egui::Id::new("inbox-search"));
        if let (false, true, Some(p)) = (typing, v.block.is_none(), items.iter().position(|i| Some(&i.0.id) == v.selected.as_ref())) {
            let step = ctx.input(|i| i.key_pressed(Key::ArrowDown) as i32 - i.key_pressed(Key::ArrowUp) as i32);
            v.selected = Some(items[(p as i32 + step).clamp(0, items.len() as i32 - 1) as usize].0.id.clone());
        }
        let sel = v.selected.as_ref().and_then(|id| items.iter().find(|i| &i.0.id == id)).map(|i| i.0.clone());
        if v.preview.as_ref().map(|p| &p.0) != sel.as_ref().map(|s| &s.id) {
            v.preview = sel.as_ref().filter(|i| i.invite_code().is_none() && timer(i).is_none()).map(|i| {
                let mut e = crate::editor::Editor::new(cardmirror_core::Doc::new(i.paras()), egui::Id::new(("inbox-view", i.id.clone())));
                e.read_only = true;
                e.request_focus = false;
                (i.id.clone(), e)
            });
        }
        let mut edits: Option<(String, String, String)> = None; // id, subject, note
        let (speech, shelf) = (self.speech.is_some(), self.settings.show_dropzone);
        let t = chrome::tokens(ctx);
        let InboxView { selected, archive, search, preview, tag_filter, senders, recency, tag_input, ticked, read_mode, block } = &mut v;
        let count = |ui: &mut egui::Ui| {
            if !items.is_empty() {
                ui.label(RichText::new(format!("{} item{}", items.len(), if items.len() == 1 { "" } else { "s" })).size(13.6).color(t.text_muted));
            }
        };
        let ((), open) = dlg::sheet(ctx, "inbox", "Inbox", 16.8, dlg::full(ctx), count, |ui| {
            let (mut list, mut detail) = dlg::columns(ui);
            // ---- The list ----
            {
                let ui = &mut list;
                let (_, fb) = dlg::search_row(ui, egui::Id::new("inbox-search"), search, "Search messages", filters);
                let fb = fb.on_hover_text(if filters == 0 { "Filter by sender, date or tag" } else { "Filters are on: click to change or clear them" });
                dlg::popup(&fb, 300.0, |ui| {
                    egui::ScrollArea::vertical().max_height(420.0).show(ui, |ui| {
                        let none = |ui: &mut egui::Ui, s: &str| {
                            ui.horizontal(|ui| {
                                ui.add_space(6.0);
                                ui.label(RichText::new(s).size(12.8).color(t.text_muted));
                            });
                        };
                        dlg::popup_title(ui, "From");
                        let mut who: Vec<(String, String)> = Vec::new();
                        for i in &all {
                            if !i.sender_code.is_empty() && !who.iter().any(|w| w.0 == i.sender_code) {
                                who.push((i.sender_code.clone(), sender_label_with(&contacts, i)));
                            }
                        }
                        who.sort_by_key(|w| w.1.to_lowercase());
                        if who.is_empty() {
                            none(ui, "No senders yet.");
                        }
                        for (code, name) in &who {
                            let on = senders.contains(code);
                            if dlg::popup_row(ui, on, false, name) {
                                if on {
                                    senders.retain(|s| s != code);
                                } else {
                                    senders.push(code.clone());
                                }
                            }
                        }
                        dlg::popup_title(ui, "Received");
                        for (k, name) in WHEN.iter().enumerate() {
                            if dlg::popup_row(ui, *recency == k, true, name) {
                                *recency = k;
                            }
                        }
                        dlg::popup_title(ui, "Tagged");
                        if all_tags.is_empty() {
                            none(ui, "No tags yet.");
                        }
                        for tag in &all_tags {
                            if dlg::popup_row(ui, tag_filter.iter().any(|f| f.to_lowercase() == tag.to_lowercase()), false, tag) {
                                *tag_filter = sh::toggle_tag(tag_filter, tag);
                            }
                        }
                    });
                    if dlg::popup_button(ui, "Clear filters") {
                        tag_filter.clear();
                        senders.clear();
                        *recency = 0;
                        ui.close();
                    }
                });
                dlg::strip(ui, Margin { left: 7, right: 7, top: 2, bottom: 0 }, true, Color32::TRANSPARENT, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 2.0;
                        let name = |s: &str, n: usize| if n > 0 { format!("{s} {n}") } else { s.to_string() };
                        for (arch, label) in [(false, name("Inbox", n_inbox)), (true, name("Archive", n_archive))] {
                            if dlg::tab(ui, &label, q.is_empty() && *archive == arch).clicked() {
                                *archive = arch;
                                search.clear();
                                ticked.clear();
                                *selected = None;
                            }
                        }
                    });
                });
                if !ticked.is_empty() {
                    let picked = |a: bool| items.iter().any(|i| ticked.contains(&i.0.id) && i.0.archived == a);
                    let ids: Vec<String> = ticked.iter().cloned().collect();
                    let mut buttons = Vec::new();
                    if picked(false) {
                        buttons.push(("archive", "Archive"));
                    }
                    if picked(true) {
                        buttons.push(("reset", "Move to inbox"));
                    }
                    buttons.push(("trash", "Delete"));
                    let (hit, clear) = dlg::bulk_bar(ui, ticked.len(), &buttons);
                    match hit.map(|h| buttons[h].0) {
                        Some("archive") => act = Some(Act::Archive(ids, true)),
                        Some("reset") => act = Some(Act::Archive(ids, false)),
                        Some(_) => act = Some(Act::Delete(ids)),
                        None => {}
                    }
                    if clear {
                        ticked.clear();
                    }
                }
                egui::ScrollArea::vertical().id_salt("inbox-list").auto_shrink([false, false]).show(ui, |ui| {
                    egui::Frame::new().inner_margin(6).show(ui, |ui| {
                        let mut section = None;
                        for (it, snippet) in &items {
                            if !q.is_empty() && section != Some(it.archived) {
                                section = Some(it.archived);
                                let n = items.iter().filter(|i| i.0.archived == it.archived).count();
                                dlg::popup_title(ui, &format!("{} · {n}", if it.archived { "Archive" } else { "Inbox" }));
                                ui.add_space(3.0);
                            }
                            let invite = it.invite_code();
                            let label = row_label(it);
                            let badge = if timer(it).is_some() { "TMR" } else if invite.is_some() { "SES" } else { crate::dropzone::badge(&it.item_type) };
                            let o = dlg::mail_row(ui, &MailRow {
                                id: &it.id,
                                selected: sel.as_ref().is_some_and(|s| s.id == it.id),
                                unread: !it.read,
                                ticked: ticked.contains(&it.id),
                                badge: Some(badge),
                                title: it.subject.as_deref().unwrap_or(&label),
                                under: it.subject.as_ref().map(|_| label.as_str()),
                                meta: &format!("{} · {}", sender_label_with(&contacts, it), super::pills::rel_time(it.received_at)),
                                snippet: snippet.as_deref(),
                                tags: &it.tags,
                                note: it.note.is_some(),
                                link: None,
                                archived: Some(it.archived),
                            });
                            if o.tick && !ticked.remove(&it.id) {
                                ticked.insert(it.id.clone());
                            }
                            if o.archive {
                                act = Some(Act::Archive(vec![it.id.clone()], !it.archived));
                            }
                            if o.delete {
                                act = Some(Act::Delete(vec![it.id.clone()]));
                            }
                            if o.open {
                                *selected = Some(it.id.clone());
                            }
                        }
                    });
                });
            }
            // ---- The message ----
            let ui = &mut detail;
            let Some(it) = &sel else {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    let s = search.trim();
                    dlg::blurb(ui, &if !s.is_empty() {
                        format!("No messages match \u{201c}{s}\u{201d}{}.", if filters > 0 { " with these filters" } else { "" })
                    } else if filters > 0 {
                        "No messages match these filters.".into()
                    } else if *archive {
                        "Nothing archived. Archive an item to keep it without it showing in your inbox or the Receive pill.".into()
                    } else if n_archive > 0 {
                        "Your inbox is empty.".into()
                    } else {
                        "You haven't received anything yet.".into()
                    });
                });
                return;
            };
            let invite = it.invite_code();
            let clock = timer(it);
            let card = invite.is_none() && clock.is_none();
            let who = sender_label_with(&contacts, it);
            let mut subject = it.subject.clone().unwrap_or_default();
            let mut note = it.note.clone().unwrap_or_default();
            dlg::strip(ui, Margin { left: 6, right: 12, top: 8, bottom: 3 }, false, Color32::TRANSPARENT, |ui| {
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 27.0), Layout::right_to_left(Align::Min), |ui| {
                    let b = dlg::tool(ui, "tag", &if it.tags.is_empty() { "Tags".to_string() } else { format!("Tags {}", it.tags.len()) }, true, Look::Plain).on_hover_text("Tag this message");
                    if let Some(tag) = dlg::tag_popup(&b, tag_input, &all_tags, &it.tags, sh::TAG_MAX_LEN) {
                        act = Some(Act::Tags(it.id.clone(), sh::toggle_tag(&it.tags, &tag)));
                    }
                    let w = ui.available_width() - 6.0;
                    if dlg::subject(ui, egui::Id::new(("inbox-subject", &it.id)), &mut subject, "Add a name…", w).on_hover_text("Name this item (only you see the change)").changed() {
                        edits = Some((it.id.clone(), subject.clone(), note.clone()));
                    }
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.add_space(6.0 - 4.0);
                    let label = row_label(it);
                    ui.label(RichText::new(label).size(12.5).color(t.text_secondary));
                    ui.add_space(4.0);
                    let r = ui.add(egui::Label::new(RichText::new(&who).size(12.5).color(t.text_muted)).selectable(false).sense(egui::Sense::click()));
                    if !it.sender_code.is_empty() && r.on_hover_text("Copy this sender\u{2019}s pairing code").on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
                        ui.ctx().copy_text(it.sender_code.clone());
                    }
                    ui.label(RichText::new(format!("· {}", super::pills::rel_time(it.received_at))).size(12.5).color(t.text_muted)).on_hover_text(super::sharing::when(it.received_at));
                    ui.add_space(6.0);
                    dlg::chips(ui, &it.tags);
                });
            });
            dlg::strip(ui, Margin::symmetric(12, 6), true, Color32::TRANSPARENT, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(5.6, 5.0);
                    let id = || it.id.clone();
                    if card && dlg::tool(ui, "arrow-down", "Insert at cursor", true, Look::Plain).on_hover_text("Put this in the document, at the cursor").clicked() {
                        act = Some(Act::Insert(id()));
                    }
                    let (icon, label, tip) = if it.archived { ("reset", "Move to inbox", "Put this item back in your inbox") } else { ("archive", "Archive", "Keep this item, but take it out of your inbox and the Receive pill") };
                    if dlg::tool(ui, icon, label, true, Look::Plain).on_hover_text(tip).clicked() {
                        act = Some(Act::Archive(vec![id()], !it.archived));
                    }
                    if dlg::tool(ui, "trash", "Delete", true, Look::Danger).on_hover_text("Delete this item for good").clicked() {
                        act = Some(Act::Delete(vec![id()]));
                    }
                    if card {
                        if dlg::tool(ui, "add", "Make quick card", true, Look::Plain).on_hover_text("Save this message as a quick card and open it in Manage Quick Cards").clicked() {
                            act = Some(Act::QuickCard(id()));
                        }
                        if dlg::tool(ui, "copy", "Copy to clipboard", true, Look::Plain).on_hover_text("Copy these cards; paste them wherever you like").clicked() {
                            act = Some(Act::Copy(id()));
                        }
                        let (a, b) = Self::send_tools(ui, speech, shelf);
                        if a {
                            act = Some(Act::Speech(id()));
                        }
                        if b {
                            act = Some(Act::Shelf(id()));
                        }
                    }
                    if !it.sender_code.is_empty() && dlg::tool(ui, "block", "Block sender", true, Look::Danger).on_hover_text("Stop showing messages from this sender").clicked() {
                        let theirs = all.iter().filter(|i| i.sender_code == it.sender_code).count();
                        *block = Some((it.sender_code.clone(), who.clone(), theirs));
                    }
                    if card && dlg::tool(ui, "read-mode", "", true, if *read_mode { Look::Accent } else { Look::Plain }).on_hover_text(if *read_mode { "Show everything (read mode is on)" } else { "Show only the marked text" }).clicked() {
                        *read_mode = !*read_mode;
                    }
                });
            });
            let (page, notes) = dlg::split_notes(ui);
            if let Some((_, e)) = preview.as_mut() {
                e.read_mode = *read_mode;
                dlg::page(ui, page, paper, |ui| {
                    let mut scratch = crate::editor::RichClipboard::default();
                    e.ui(ui, &display, &mut scratch);
                });
            } else if let Some(code) = &invite {
                // An invitation: what it is, who sent it, and the way in.
                let view = code.starts_with("cmview1.");
                let card = egui::Rect::from_center_size(page.center(), egui::vec2(page.width().min(420.0), 190.0));
                let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("invite").max_rect(card).layout(Layout::top_down(Align::Center)));
                ui.spacing_mut().item_spacing.y = 8.0;
                ui.label(chrome::css_job(if view { "VIEW-ONLY SESSION INVITATION" } else { "CO-EDITING SESSION INVITATION" }, 11.5, chrome::bold_family(), t.text_muted, 0.46, 400.0));
                ui.label(bold(if it.label.trim().is_empty() { "Untitled document" } else { &it.label }).size(18.4).color(t.text));
                ui.label(RichText::new(format!("From {who}")).size(13.6).color(t.text_secondary));
                ui.label(RichText::new(if view { "You will see every edit live. Editing is off." } else { "You and everyone else in the session edit the same document live." }).size(13.6).color(t.text_muted));
                ui.add_space(4.0);
                if dlg::primary(&mut ui, if view { "Watch session" } else { "Join session" }, true, false).clicked() {
                    act = Some(Act::Join(it.id.clone()));
                }
            }
            if clock.is_some() {
                let r = egui::Rect::from_center_size(page.center(), egui::vec2(page.width().min(420.0), 110.0));
                let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("timer").max_rect(r).layout(Layout::top_down(Align::Center)));
                ui.spacing_mut().item_spacing.y = 12.0;
                ui.label(RichText::new("Join to make your timer follow theirs.").size(13.6).color(t.text_muted));
                if dlg::primary(&mut ui, "Join", true, false).clicked() {
                    act = Some(Act::Join(it.id.clone()));
                }
            }
            if dlg::notes(ui, notes, egui::Id::new(("inbox-note", &it.id)), &mut note, "Only you see these. They are never sent to anyone else.", "Write a note about this…", 4000).changed() {
                edits = Some((it.id.clone(), subject, note));
            }
        });
        if let Some((id, subject, note)) = edits {
            if let Some(i) = self.sharing.inbox.iter_mut().find(|i| i.id == id) {
                // Kept as typed (a trailing space is on its way to a next
                // word); it is tidied when the window closes.
                i.subject = (!subject.trim().is_empty()).then(|| subject.chars().take(pairing::SUBJECT_MAX).collect());
                i.note = (!note.trim().is_empty()).then_some(note);
            }
            pairing::save_inbox(&self.sharing.inbox);
        }
        // Selecting a message marks it read.
        if let Some(i) = sel.as_ref().and_then(|s| self.sharing.inbox.iter_mut().find(|i| i.id == s.id && !i.read)) {
            i.read = true;
            pairing::save_inbox(&self.sharing.inbox);
        }
        let mut stay = open || v.block.is_some();
        if let Some((code, who, n)) = v.block.clone() {
            let msg = format!("{} will be hidden, and anything they send from now on will not appear. Nothing is deleted: you can unblock them under Settings \u{2192} Collaboration \u{2192} Blocked senders.", if n == 1 { "Their message".to_string() } else { format!("Their {n} messages") });
            match chrome::confirm(ctx, "inbox-block", &format!("Block {who}?"), &msg, "Block", "Cancel") {
                None => {}
                Some(yes) => {
                    v.block = None;
                    if yes {
                        let code = sh::normalize_code(&code);
                        if !self.settings.blocked_codes.iter().any(|c| sh::normalize_code(c) == code) {
                            self.settings.blocked_codes.push(code);
                        }
                        v.selected = None;
                        self.say(format!("Blocked {who}."), ctx);
                    }
                }
            }
        }
        let item = |s: &Self, id: &str| s.sharing.inbox.iter().find(|i| i.id == id).cloned();
        // The next one down takes the place of a message that leaves the list.
        let after = |ids: &[String]| {
            let at = sel.as_ref().filter(|s| ids.contains(&s.id)).and_then(|s| items.iter().position(|i| i.0.id == s.id))?;
            items[at..].iter().chain(items[..at].iter().rev()).find(|i| !ids.contains(&i.0.id)).map(|i| i.0.id.clone())
        };
        match act {
            None => {}
            Some(Act::Insert(id)) => {
                self.insert_item(&id, false);
                stay = false;
            }
            Some(Act::Archive(ids, on)) => {
                v.selected = after(&ids).or(v.selected).filter(|s| !ids.contains(s) || !q.is_empty());
                for i in self.sharing.inbox.iter_mut().filter(|i| ids.contains(&i.id)) {
                    i.archived = on;
                }
                v.ticked.clear();
                pairing::save_inbox(&self.sharing.inbox);
            }
            Some(Act::Delete(ids)) => {
                v.selected = after(&ids).or(v.selected).filter(|s| !ids.contains(s));
                self.sharing.inbox.retain(|i| !ids.contains(&i.id));
                v.ticked.clear();
                pairing::save_inbox(&self.sharing.inbox);
            }
            Some(Act::QuickCard(id)) => {
                if let Some(i) = item(self, &id) {
                    let name = i.subject.as_deref().map(str::trim).unwrap_or(&i.label).to_string();
                    let card = crate::quick_cards::QuickCard::new(&name, i.tags.clone(), &i.paras(), "", i.note.as_deref().unwrap_or(""));
                    let new = card.id.clone();
                    self.qc.update(|cards| cards.push(card));
                    self.open_quick_card(new);
                    self.say(format!("Made quick card “{name}”"), ctx);
                    stay = false;
                }
            }
            Some(Act::Copy(id)) => {
                if let Some(i) = item(self, &id) {
                    self.copy_paras(i.paras(), ctx);
                }
            }
            Some(Act::Speech(id)) => {
                if let Some(i) = item(self, &id) {
                    self.paras_to_speech(&i.paras(), ctx);
                }
            }
            Some(Act::Shelf(id)) => {
                if let Some(i) = item(self, &id) {
                    self.paras_to_dropzone(&i.paras(), ctx);
                }
            }
            Some(Act::Join(id)) => {
                if let Some(t) = item(self, &id).and_then(|i| timer(&i)) {
                    self.ask_join_timer(t, id, ctx);
                    stay = false;
                } else if let Some(code) = item(self, &id).and_then(|i| i.invite_code()) {
                    self.join_session(&code, ctx);
                    stay = false;
                }
            }
            Some(Act::Tags(id, tags)) => {
                if let Some(i) = self.sharing.inbox.iter_mut().find(|i| i.id == id) {
                    i.tags = sh::clean_tags(&tags);
                }
                pairing::save_inbox(&self.sharing.inbox);
            }
        }
        if stay {
            self.sharing.inbox_view = Some(v);
        } else {
            for i in &mut self.sharing.inbox {
                i.subject = i.subject.as_deref().map(pairing::clean_subject).filter(|s| !s.is_empty());
            }
            pairing::save_inbox(&self.sharing.inbox);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn the_date_filter() {
        let now = crate::reading::now_ms() as u64;
        let ago = |days: u64| now - days * 86_400_000 - 1000;
        assert!(recent(ago(400), 0));
        assert!(recent(now, 1) && !recent(ago(1), 1));
        assert!(recent(ago(6), 2) && !recent(ago(7), 2));
        assert!(recent(ago(29), 3) && !recent(ago(30), 3));
    }

    #[test]
    fn what_a_row_says() {
        assert_eq!(invite_label("cmview1.x", "1AC"), "Invited you to watch \u{201c}1AC\u{201d}");
        assert_eq!(invite_label("cmshare1.x", " "), "Invited you to a collaboration session");
        let timer = InboxItem { item_type: "timer-invite".into(), slice_json: serde_json::json!({"code": "cmshare1.x", "from": "Alex"}), ..Default::default() };
        assert_eq!(row_label(&timer), "Alex shared a timer with you");
    }
}
