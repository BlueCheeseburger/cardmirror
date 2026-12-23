//! Quick Cards: which tags Search Everything offers, and Manage Quick Cards
//! (`quick-cards-manage-ui.ts`), the window with every card's list, content,
//! tags and notes.

use std::collections::HashSet;

use cardmirror_core::Doc;
use eframe::egui::{self, Align, Color32, Key, Layout, Margin, RichText};

use super::App;
use crate::chrome;
use crate::dlg::{self, Look, MailRow};
use crate::editor::{Editor, RichClipboard};
use crate::quick_cards::{distinct_tags, QuickCard};

/// The longest a tag may be.
const TAG_MAX: usize = 60;

/// The open card's edits, kept until Save.
struct Draft {
    id: String,
    name: String,
    tags: Vec<String>,
    note: String,
    editor: Editor,
    /// The editor's change count when it opened (content is rewritten only
    /// if it moved).
    opened: u64,
    /// The stored card this began from.
    stamp: f64,
}

impl Draft {
    fn new(c: &QuickCard) -> Draft {
        let mut paras = c.paras();
        if paras.is_empty() {
            paras.push(cardmirror_core::Para::new(cardmirror_core::Kind::Normal, Vec::new()));
        }
        let mut editor = Editor::new(Doc::new(paras), egui::Id::new(("qc-manage", &c.id)));
        editor.request_focus = false;
        // A card kept in a file is edited there.
        editor.read_only = c.link().is_some();
        Draft { id: c.id.clone(), name: c.name.clone(), tags: c.tags.clone(), note: c.note.clone(), opened: editor.changes, editor, stamp: c.updated_at }
    }

    fn dirty(&self, c: &QuickCard) -> bool {
        self.name.trim() != c.name || self.tags != c.tags || self.note.trim_end() != c.note || self.editor.changes != self.opened
    }
}

/// A question over the window.
enum Ask {
    /// Leave the open card's edits: for another card, or (None) to close.
    Discard(Option<String>),
    Delete(Vec<String>),
    Unlink(String, String),
}

#[derive(Default)]
pub struct Manage {
    query: String,
    tag_filter: Vec<String>,
    by_name: bool,
    ticked: HashSet<String>,
    selected: Option<String>,
    draft: Option<Draft>,
    read_mode: bool,
    tag_input: String,
    active_filter: String,
    ask: Option<Ask>,
    /// Add from file or Open file, waiting for the window to close.
    then: Option<Then>,
}

enum Then {
    FromFile,
    Open(String),
}

impl Manage {
    /// The card's editor, when it has the keyboard.
    pub(super) fn editor_with(&mut self, focused: Option<egui::Id>) -> Option<&mut Editor> {
        self.draft.as_mut().map(|d| &mut d.editor).filter(|e| Some(e.id) == focused && !e.read_only)
    }
}

/// The tick-list of tags whose cards Search Everything offers.
fn active_tags(ui: &mut egui::Ui, filter: &mut String, all: &[String], active: &mut Vec<String>) {
    let t = chrome::tokens_ui(ui);
    ui.add(egui::TextEdit::singleline(filter).hint_text("Filter tags…").font(egui::FontId::proportional(13.6)).desired_width(f32::INFINITY).margin(Margin::symmetric(8, 5)));
    ui.add_space(5.0);
    if all.is_empty() {
        ui.label(RichText::new("No tags yet.").size(12.8).color(t.text_muted));
    }
    let q = filter.trim().to_lowercase();
    egui::ScrollArea::vertical().max_height(220.0).show(ui, |ui| {
        for tag in all.iter().filter(|t| t.to_lowercase().contains(&q)) {
            let on = active.iter().any(|a| a.to_lowercase() == tag.to_lowercase());
            if dlg::popup_row(ui, on, false, tag) {
                if on {
                    active.retain(|a| a.to_lowercase() != tag.to_lowercase());
                } else {
                    active.push(tag.clone());
                }
            }
        }
    });
    ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
        if dlg::link(ui, "Clear filter").clicked() {
            active.clear();
        }
    });
}

impl App {
    /// The ribbon's tag button: a pop-up under it.
    pub(super) fn active_tags_popup(&mut self, ctx: &egui::Context) {
        let Some((at, filter)) = self.qc_tags.as_mut() else { return };
        let t = chrome::tokens(ctx);
        let all = distinct_tags(&self.qc.cards);
        let fresh = !ctx.data(|d| d.get_temp::<bool>(egui::Id::new("qc-tags-up")).unwrap_or(false));
        ctx.data_mut(|d| d.insert_temp(egui::Id::new("qc-tags-up"), true));
        let area = egui::Area::new(egui::Id::new("qc-tags")).order(egui::Order::Foreground).fixed_pos(*at).constrain(true).show(ctx, |ui| {
            egui::Frame::new().fill(t.bg).stroke(egui::Stroke::new(1.0_f32, t.border)).corner_radius(8).shadow(egui::Shadow { offset: [0, 8], blur: 24, spread: 0, color: Color32::from_black_alpha(90) }).inner_margin(8).show(ui, |ui| {
                ui.set_width(224.0);
                ui.spacing_mut().item_spacing = egui::vec2(6.0, 1.0);
                active_tags(ui, filter, &all, &mut self.settings.quick_card_active_tags);
            });
        });
        let out = !fresh && ctx.input(|i| i.pointer.any_pressed() && i.pointer.interact_pos().is_some_and(|p| !area.response.rect.contains(p)));
        if out || ctx.input_mut(|i| i.consume_key(egui::Modifiers::NONE, Key::Escape)) {
            self.close_active_tags(ctx);
        }
    }

    pub(super) fn close_active_tags(&mut self, ctx: &egui::Context) {
        self.qc_tags = None;
        ctx.data_mut(|d| d.remove::<bool>(egui::Id::new("qc-tags-up")));
    }

    /// Put a quick card in the document. One kept in a file is read from it
    /// first; when that fails, its last copy goes in and a notice says so.
    pub(super) fn insert_quick_card(&mut self, i: usize, at_end: bool, ctx: &egui::Context) {
        let Some(c) = self.qc.cards.get(i) else { return };
        let link = c.link();
        let r = crate::quick_cards::resolve(c);
        if let Some(card) = r.refreshed {
            let id = card.id.clone();
            self.qc.update(|cards| {
                if let Some(c) = cards.iter_mut().find(|c| c.id == id) {
                    *c = card;
                }
            });
        }
        if let (Some(p), Some(l)) = (&r.problem, link) {
            self.say(format!("{} Inserted its last copy, which may be out of date.", p.message(&l)), ctx);
        }
        let e = &mut self.tabs[self.active].editor;
        if at_end {
            let last = e.doc.paras.len() - 1;
            e.sel = cardmirror_core::Selection::caret(cardmirror_core::Pos::new(last, e.doc.paras[last].len()));
        }
        e.insert_paras(&r.paras);
    }

    /// A card in one of these windows goes to the speech document's cursor.
    pub(super) fn paras_to_speech(&mut self, paras: &[cardmirror_core::Para], ctx: &egui::Context) {
        let Some(s) = self.speech else { return };
        if let Some(t) = self.tab_by_uid_mut(s) {
            t.editor.send_paras(paras, false);
            self.sent_undo = Some((s, t.editor.changes));
            self.say("Sent to the speech document", ctx);
        }
    }

    pub(super) fn paras_to_dropzone(&mut self, paras: &[cardmirror_core::Para], ctx: &egui::Context) {
        let n = self.dropzone.add(paras);
        self.say(if n == 1 { "Added to the dropzone shelf".to_string() } else { format!("Added {n} items to the dropzone shelf") }, ctx);
    }

    pub(super) fn copy_paras(&mut self, paras: Vec<cardmirror_core::Para>, ctx: &egui::Context) {
        let text = paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n");
        self.clipboard = RichClipboard { text, paras, html: None, threads: Vec::new() };
        crate::clip::publish(ctx, &self.clipboard, &self.settings.display);
        self.say("Copied to the clipboard", ctx);
    }

    /// Send to speech and Send to dropzone, as the Inbox and this window show
    /// them: (speech, dropzone) pressed.
    pub(super) fn send_tools(ui: &mut egui::Ui, speech: bool, shelf: bool) -> (bool, bool) {
        let a = dlg::tool(ui, "send-cursor", "Send to speech", speech, Look::Plain).on_hover_text(if speech { "Insert this card into the speech document, at its cursor" } else { "No speech document: create one, or pin a document as the speech doc, to send there" });
        let b = dlg::tool(ui, "shelf", "Send to dropzone", shelf, Look::Plain).on_hover_text(if shelf { "Put this card on the dropzone shelf" } else { "The dropzone shelf is off: turn it on in Settings to send there" });
        (a.clicked() && speech, b.clicked() && shelf)
    }

    /// Manage Quick Cards, opened on one card.
    pub(super) fn open_quick_card(&mut self, id: String) {
        self.qc_man.selected = Some(id);
        self.qc_manage = true;
    }

    fn export_quick_cards(&mut self, ids: Option<&HashSet<String>>, ctx: &egui::Context) {
        let cards: Vec<&QuickCard> = self.qc.cards.iter().filter(|c| ids.is_none_or(|s| s.contains(&c.id))).collect();
        if cards.is_empty() {
            return self.say("No quick cards to export.", ctx);
        }
        let n = cards.len();
        let json = serde_json::to_string_pretty(&serde_json::json!({ "version": 1, "cards": cards })).unwrap_or_default();
        let Some(p) = rfd::FileDialog::new().set_file_name("quick-cards.json").add_filter("JSON", &["json"]).save_file() else { return };
        match std::fs::write(&p, json) {
            Ok(()) => self.say(format!("Exported {n} quick card{}.", if n == 1 { "" } else { "s" }), ctx),
            Err(e) => self.say(format!("Couldn't save the file: {e}"), ctx),
        }
    }

    fn import_quick_cards(&mut self, ctx: &egui::Context) {
        let Some(p) = rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file() else { return };
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Some(v) = std::fs::read(&p).ok().and_then(|b| serde_json::from_slice::<serde_json::Value>(&b).ok()) else {
            return self.say(format!("Couldn't read \u{201c}{name}\u{201d} as JSON."), ctx);
        };
        let Some((cards, bad)) = crate::quick_cards::from_export(&v) else {
            return self.say(format!("\u{201c}{name}\u{201d} doesn't look like a quick-cards export."), ctx);
        };
        let n = cards.len();
        let skipped = if bad > 0 { format!(" Skipped {bad} record{} that couldn't be read.", if bad == 1 { "" } else { "s" }) } else { String::new() };
        if n == 0 {
            return self.say(format!("No importable quick cards found in that file.{skipped}"), ctx);
        }
        self.qc.update(|all| all.extend(cards));
        self.say(format!("Imported {n} quick card{}.{skipped}", if n == 1 { "" } else { "s" }), ctx);
    }

    /// Save the open card's edits. False (with a notice) when its name is
    /// empty or taken.
    fn save_quick_card(&mut self, d: &mut Draft, ctx: &egui::Context) -> bool {
        let name = d.name.trim().to_string();
        if name.is_empty() {
            self.say("Give the quick card a name.", ctx);
            return false;
        }
        if self.qc.is_duplicate(&name, &d.tags, Some(&d.id)) {
            self.say(if d.tags.is_empty() { format!("Another quick card named \u{201c}{name}\u{201d} (no tags) already exists.") } else { format!("Another quick card named \u{201c}{name}\u{201d} with those tags already exists.") }, ctx);
            return false;
        }
        let paras = (d.editor.changes != d.opened && !d.editor.read_only).then(|| d.editor.doc.paras.clone());
        let now = crate::reading::now_ms() as f64;
        self.qc.update(|cards| {
            if let Some(c) = cards.iter_mut().find(|c| c.id == d.id) {
                c.name = name.clone();
                c.tags = d.tags.clone();
                c.note = d.note.trim_end().chars().take(4000).collect();
                if let Some(p) = &paras {
                    c.content_json = cardmirror_core::native::slice_json(p);
                }
                c.updated_at = now;
                c.reindex();
            }
        });
        d.name = name;
        d.opened = d.editor.changes;
        d.stamp = now;
        true
    }

    pub(super) fn manage_quick_cards(&mut self, ctx: &egui::Context) {
        if !self.qc_manage {
            return;
        }
        let mut m = std::mem::take(&mut self.qc_man);
        let all_tags = distinct_tags(&self.qc.cards);
        // The rows: filtered by tag, then searched, then in order.
        let want: Vec<String> = m.tag_filter.iter().map(|t| t.to_lowercase()).collect();
        let q = m.query.trim().to_lowercase();
        let mut rows: Vec<(usize, u8, Option<String>)> = Vec::new();
        for (i, c) in self.qc.cards.iter().enumerate() {
            if !want.is_empty() && !c.tags_lower.iter().any(|t| want.contains(t)) {
                continue;
            }
            let rank = if q.is_empty() || c.name_lower.contains(&q) {
                Some((0, None))
            } else if c.tags_lower.iter().any(|t| t.contains(&q)) {
                Some((1, None))
            } else if c.text_lower.contains(&q) {
                Some((2, Some(crate::quick_cards::around(&c.paras().iter().map(|p| p.text()).collect::<Vec<_>>().join(" "), &q))))
            } else if c.note.to_lowercase().contains(&q) {
                Some((3, Some(crate::quick_cards::around(&c.note, &q))))
            } else {
                None
            };
            if let Some((r, s)) = rank {
                rows.push((i, r, s));
            }
        }
        rows.sort_by(|a, b| {
            let (x, y) = (&self.qc.cards[a.0], &self.qc.cards[b.0]);
            a.1.cmp(&b.1).then_with(|| if m.by_name { x.name_lower.cmp(&y.name_lower) } else { y.updated_at.total_cmp(&x.updated_at) })
        });
        m.ticked.retain(|id| rows.iter().any(|r| &self.qc.cards[r.0].id == id));
        if m.selected.as_ref().is_none_or(|id| !self.qc.cards.iter().any(|c| &c.id == id)) {
            m.selected = rows.first().map(|r| self.qc.cards[r.0].id.clone());
        }
        let card = m.selected.as_ref().and_then(|id| self.qc.cards.iter().find(|c| &c.id == id)).cloned();
        // Load the card's page, and again when it changed elsewhere and
        // nothing here is unsaved.
        match &card {
            None => m.draft = None,
            Some(c) => {
                if m.draft.as_ref().is_none_or(|d| d.id != c.id || (d.stamp != c.updated_at && d.editor.changes == d.opened)) {
                    m.draft = Some(Draft::new(c));
                }
            }
        }
        let dirty = match (&card, &m.draft) {
            (Some(c), Some(d)) => d.dirty(c),
            _ => false,
        };
        let mut go: Option<String> = None;
        let mut delete: Vec<String> = Vec::new();
        let (mut from_file, mut import, mut export_all, mut export_ticked, mut clear) = (false, false, false, false, false);
        let (mut save, mut export_one, mut copy, mut unlink, mut open_file) = (false, false, false, false, None);
        let mut send = (false, false);
        let display = self.settings.display.clone();
        let paper = display.palette().page;
        let (speech, shelf) = (self.speech.is_some(), self.settings.show_dropzone);
        let mut active = self.settings.quick_card_active_tags.clone();
        let t = chrome::tokens(ctx);
        let Manage { query, tag_filter, by_name, ticked, draft, read_mode, tag_input, active_filter, .. } = &mut m;
        let head = |ui: &mut egui::Ui| {
            ui.spacing_mut().button_padding = egui::vec2(12.8, 5.5);
            let b = |ui: &mut egui::Ui, s: &str| crate::chrome::fill_btn(ui, true, egui::Button::new(RichText::new(s).size(13.6).color(t.text)).stroke(egui::Stroke::new(1.0_f32, t.border)).corner_radius(4), t.bg);
            export_all = b(ui, "Export all").clicked();
            import = b(ui, "Import…").clicked();
            let a = b(ui, &if active.is_empty() { "Active tags: all".to_string() } else { format!("Active tags: {}", active.len()) }).on_hover_text("This controls which quick cards appear in search results");
            dlg::popup(&a, 240.0, |ui| active_tags(ui, active_filter, &all_tags, &mut active));
            from_file = b(ui, "Add from file…").on_hover_text("Make a quick card that points at a header in a file: using it inserts whatever is under that header at the time").clicked();
        };
        let ((), open) = dlg::sheet(ctx, "manage-quick-cards", "Quick Cards", 19.2, dlg::full(ctx), head, |ui| {
            let (mut list, mut detail) = dlg::columns(ui);
            // ---- The list ----
            {
                let ui = &mut list;
                let (_, fb) = dlg::search_row(ui, egui::Id::new("qc-manage-search"), query, "Search quick cards", usize::from(!tag_filter.is_empty()));
                let fb = fb.on_hover_text(if tag_filter.is_empty() { "Filter by tag" } else { "Filters are on: click to change or clear them" });
                dlg::popup(&fb, 300.0, |ui| {
                    dlg::popup_title(ui, "Tagged");
                    if all_tags.is_empty() {
                        ui.label(RichText::new("  No tags yet.").size(12.8).color(t.text_muted));
                    }
                    for tag in &all_tags {
                        let on = tag_filter.iter().any(|f| f.to_lowercase() == tag.to_lowercase());
                        if dlg::popup_row(ui, on, false, tag) {
                            if on {
                                tag_filter.retain(|f| f.to_lowercase() != tag.to_lowercase());
                            } else {
                                tag_filter.push(tag.clone());
                            }
                        }
                    }
                    if dlg::popup_button(ui, "Clear filters") {
                        tag_filter.clear();
                        ui.close();
                    }
                });
                dlg::strip(ui, Margin { left: 7, right: 7, top: 4, bottom: 7 }, true, Color32::TRANSPARENT, |ui| {
                    ui.horizontal(|ui| {
                        ui.spacing_mut().button_padding = egui::vec2(8.0, 4.0);
                        egui::ComboBox::from_id_salt("qc-sort").width(130.0).selected_text(RichText::new(if *by_name { "Name" } else { "Recently updated" }).size(13.1)).show_ui(ui, |ui| {
                            ui.selectable_value(by_name, false, "Recently updated");
                            ui.selectable_value(by_name, true, "Name");
                        });
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.label(RichText::new(format!("{} card{}", rows.len(), if rows.len() == 1 { "" } else { "s" })).size(12.5).color(t.text_muted));
                        });
                    });
                });
                if !ticked.is_empty() {
                    let (hit, c) = dlg::bulk_bar(ui, ticked.len(), &[("download", "Export"), ("trash", "Delete")]);
                    export_ticked = hit == Some(0);
                    if hit == Some(1) {
                        delete = ticked.iter().cloned().collect();
                    }
                    clear = c;
                }
                egui::ScrollArea::vertical().id_salt("qc-list").auto_shrink([false, false]).show(ui, |ui| {
                    egui::Frame::new().inner_margin(6).show(ui, |ui| {
                        if let Some(e) = &self.qc.error {
                            dlg::error(ui, e);
                        }
                        if self.qc.waiting() {
                            dlg::blurb(ui, crate::shared::WAITING);
                        }
                        if rows.is_empty() {
                            let s = query.trim();
                            dlg::blurb(ui, &if self.qc.cards.is_empty() {
                                "No quick cards yet. Select text in a document and use Add Quick Card.".to_string()
                            } else if s.is_empty() {
                                "No quick cards match these filters.".to_string()
                            } else {
                                format!("No quick cards match \u{201c}{s}\u{201d}{}.", if tag_filter.is_empty() { "" } else { " with these filters" })
                            });
                        }
                        for (i, _, snippet) in &rows {
                            let c = &self.qc.cards[*i];
                            let link = c.link().map(|l| format!("From a file: \u{201c}{}\u{201d} in {}", l.heading_text, l.file_name));
                            let o = dlg::mail_row(ui, &MailRow {
                                id: &c.id,
                                selected: card.as_ref().is_some_and(|x| x.id == c.id),
                                unread: false,
                                ticked: ticked.contains(&c.id),
                                badge: None,
                                title: &c.name,
                                under: None,
                                meta: &super::pills::rel_time(c.updated_at as u64),
                                snippet: snippet.as_deref(),
                                tags: &c.tags,
                                note: !c.note.is_empty(),
                                link: link.as_deref(),
                                archived: None,
                            });
                            if o.tick && !ticked.remove(&c.id) {
                                ticked.insert(c.id.clone());
                            }
                            if o.delete {
                                delete = vec![c.id.clone()];
                            }
                            if o.open {
                                go = Some(c.id.clone());
                            }
                        }
                    });
                });
            }
            // ---- The card ----
            let ui = &mut detail;
            let (Some(c), Some(d)) = (&card, draft.as_mut()) else {
                ui.add_space(12.0);
                ui.horizontal(|ui| {
                    ui.add_space(12.0);
                    dlg::blurb(ui, if self.qc.cards.is_empty() { "No quick cards yet." } else { "Select a quick card to edit." });
                });
                return;
            };
            let l = c.link();
            dlg::strip(ui, Margin { left: 6, right: 12, top: 8, bottom: 3 }, false, Color32::TRANSPARENT, |ui| {
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 27.0), Layout::right_to_left(Align::Min), |ui| {
                    let b = dlg::tool(ui, "tag", &if d.tags.is_empty() { "Tags".to_string() } else { format!("Tags {}", d.tags.len()) }, true, Look::Plain).on_hover_text("Tag this quick card");
                    let mut all = all_tags.clone();
                    all.extend(d.tags.iter().filter(|t| !all_tags.iter().any(|a| a.to_lowercase() == t.to_lowercase())).cloned().collect::<Vec<_>>());
                    all.sort_by_key(|t| t.to_lowercase());
                    if let Some(tag) = dlg::tag_popup(&b, tag_input, &all, &d.tags, TAG_MAX) {
                        match d.tags.iter().position(|t| t.to_lowercase() == tag.to_lowercase()) {
                            Some(i) => drop(d.tags.remove(i)),
                            None => d.tags.push(tag),
                        }
                    }
                    let w = ui.available_width() - 6.0;
                    dlg::subject(ui, egui::Id::new(("qc-name", &d.id)), &mut d.name, "Name this quick card…", w).on_hover_text("The card's name: what you search for to insert it");
                });
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing.x = 4.0;
                    ui.add_space(6.0 - 4.0);
                    let from = match &l {
                        Some(l) => format!("From \u{201c}{}\u{201d} in {}", l.heading_text, l.file_name),
                        None => format!("Updated {}", super::pills::rel_time(c.updated_at as u64)),
                    };
                    let r = ui.label(RichText::new(from).size(12.5).color(t.text_muted));
                    if let Some(l) = &l {
                        r.on_hover_text(&l.path);
                    }
                    ui.add_space(6.0);
                    dlg::chips(ui, &d.tags);
                });
            });
            dlg::strip(ui, Margin::symmetric(12, 6), true, Color32::TRANSPARENT, |ui| {
                ui.horizontal_wrapped(|ui| {
                    ui.spacing_mut().item_spacing = egui::vec2(5.6, 5.0);
                    save = dlg::tool(ui, "save", "Save", dirty, if dirty { Look::Accent } else { Look::Plain }).on_hover_text(if dirty { "Save your changes to this quick card" } else { "Nothing to save" }).clicked() && dirty;
                    if dlg::tool(ui, "trash", "Delete", true, Look::Danger).on_hover_text("Delete this quick card for good").clicked() {
                        delete = vec![c.id.clone()];
                    }
                    if let Some(l) = &l {
                        if dlg::tool(ui, "open", "Open file", true, Look::Plain).on_hover_text(format!("Open {}, where this card's content is kept", l.file_name)).clicked() {
                            open_file = Some(l.path.clone());
                        }
                        unlink = dlg::tool(ui, "link-broken", "Unlink", true, Look::Plain).on_hover_text(format!("Stop reading this card from {} and edit it here instead", l.file_name)).clicked();
                    }
                    copy = dlg::tool(ui, "copy", "Copy to clipboard", true, Look::Plain).on_hover_text("Copy the card; paste it wherever you like").clicked();
                    export_one = dlg::tool(ui, "download", "Export", true, Look::Plain).on_hover_text("Save this quick card to a file").clicked();
                    send = Self::send_tools(ui, speech, shelf);
                    if dlg::tool(ui, "read-mode", "", true, if *read_mode { Look::Accent } else { Look::Plain }).on_hover_text(if *read_mode { "Show everything (read mode is on)" } else { "Read mode: show only the marked text" }).clicked() {
                        *read_mode = !*read_mode;
                    }
                    if dirty {
                        ui.label(RichText::new("Unsaved changes").size(12.5).color(t.text_muted));
                    }
                });
            });
            if let Some(l) = &l {
                egui::Frame::new().outer_margin(Margin { left: 6, right: 6, top: 6, bottom: 0 }).fill(t.surface).stroke(egui::Stroke::new(1.0_f32, t.border_soft)).corner_radius(6).inner_margin(Margin::symmetric(10, 6)).show(ui, |ui| {
                    ui.set_width(ui.available_width() - 6.0);
                    ui.add(egui::Label::new(RichText::new(format!("This quick card is read from \u{201c}{}\u{201d} in {} each time you use it. To change its content, edit the file.", l.heading_text, l.file_name)).size(12.8).color(t.text_secondary)).wrap());
                });
            }
            let (page, notes) = dlg::split_notes(ui);
            d.editor.read_mode = *read_mode;
            dlg::page(ui, page, paper, |ui| d.editor.ui(ui, &display, &mut self.clipboard));
            dlg::notes(ui, notes, egui::Id::new(("qc-note", &d.id)), &mut d.note, "Only you see these. Not inserted with the card.", "Write a note about this card…", 4000);
        });
        self.settings.quick_card_active_tags = active;
        // Up and Down go through the list while nothing is being typed.
        if m.ask.is_none() && ctx.memory(|m| m.focused().is_none()) {
            let step = ctx.input(|i| i.key_pressed(Key::ArrowDown) as i32 - i.key_pressed(Key::ArrowUp) as i32);
            if step != 0 && !rows.is_empty() {
                let at = rows.iter().position(|r| Some(&self.qc.cards[r.0].id) == m.selected.as_ref()).unwrap_or(0) as i32;
                go = Some(self.qc.cards[rows[(at + step).clamp(0, rows.len() as i32 - 1) as usize].0].id.clone());
            }
        }
        let content = |m: &Manage| m.draft.as_ref().map(|d| d.editor.doc.paras.clone()).unwrap_or_default();
        if save {
            if let Some(mut d) = m.draft.take() {
                self.save_quick_card(&mut d, ctx);
                m.draft = Some(d);
            }
        }
        if copy {
            self.copy_paras(content(&m), ctx);
        }
        if send.0 {
            self.paras_to_speech(&content(&m), ctx);
        }
        if send.1 {
            self.paras_to_dropzone(&content(&m), ctx);
        }
        if export_all {
            self.export_quick_cards(None, ctx);
        }
        if export_ticked {
            self.export_quick_cards(Some(&m.ticked), ctx);
        }
        if let (true, Some(c)) = (export_one, &card) {
            self.export_quick_cards(Some(&HashSet::from([c.id.clone()])), ctx);
        }
        if clear {
            m.ticked.clear();
        }
        if import {
            self.import_quick_cards(ctx);
        }
        if !delete.is_empty() {
            m.ask = Some(Ask::Delete(delete));
        }
        if let (true, Some(c)) = (unlink, &card) {
            if let Some(l) = c.link() {
                // Read the file first, so the question can say what is kept.
                let keeping = match crate::quick_cards::resolve(c).problem {
                    Some(p) => format!("{} The card will keep the last copy it has, which may be out of date.", p.message(&l)),
                    None => "The card will keep the content the file has right now.".into(),
                };
                m.ask = Some(Ask::Unlink(c.id.clone(), format!("Unlink \u{201c}{}\u{201d} from \u{201c}{}\u{201d} in {}?\n\n{keeping} After that it no longer follows the file: you edit it here, and changes to the file do not reach it. The file itself is not changed. This cannot be undone.", c.name, l.heading_text, l.file_name)));
            }
        }
        if let Some(id) = go.filter(|id| Some(id) != m.selected.as_ref()) {
            if dirty {
                m.ask = Some(Ask::Discard(Some(id)));
            } else {
                m.selected = Some(id);
            }
        }
        let mut close = false;
        if !open && m.ask.is_none() {
            if dirty {
                m.ask = Some(Ask::Discard(None));
            } else {
                close = true;
            }
        }
        if let Some(a) = m.ask.take() {
            let answer = match &a {
                Ask::Discard(_) => chrome::confirm(ctx, "qc-discard", "Discard unsaved changes?", "The changes to this quick card haven't been saved.", "Discard", "Cancel"),
                Ask::Delete(ids) => {
                    let one = ids.first().filter(|_| ids.len() == 1).and_then(|id| self.qc.cards.iter().find(|c| &c.id == id));
                    let msg = match one {
                        Some(c) => format!("Delete the quick card \u{201c}{}\u{201d}? This cannot be undone.", c.name),
                        None => format!("Delete {} quick cards? This cannot be undone.", ids.len()),
                    };
                    chrome::confirm(ctx, "qc-delete", if ids.len() == 1 { "Delete this quick card?" } else { "Delete these quick cards?" }, &msg, "Delete", "Cancel")
                }
                Ask::Unlink(_, msg) => chrome::confirm(ctx, "qc-unlink", "Unlink this quick card?", msg, "Unlink", "Cancel"),
            };
            match (answer, a) {
                (None, a) => m.ask = Some(a),
                (Some(false), _) => m.then = None,
                (Some(true), Ask::Discard(next)) => {
                    m.draft = None;
                    match next {
                        Some(id) => m.selected = Some(id),
                        None => close = true,
                    }
                }
                (Some(true), Ask::Delete(ids)) => {
                    self.qc.update(|cards| cards.retain(|c| !ids.contains(&c.id)));
                    m.ticked.clear();
                    if m.selected.as_ref().is_some_and(|s| ids.contains(s)) {
                        m.selected = None;
                        m.draft = None;
                    }
                }
                (Some(true), Ask::Unlink(id, _)) => {
                    if let Some(c) = self.qc.cards.iter().find(|c| c.id == id) {
                        let mut kept = crate::quick_cards::resolve(c).refreshed.unwrap_or_else(|| c.clone());
                        kept.extra.remove("link");
                        kept.updated_at = crate::reading::now_ms() as f64;
                        let name = kept.name.clone();
                        self.qc.update(|cards| {
                            if let Some(c) = cards.iter_mut().find(|c| c.id == id) {
                                *c = kept;
                            }
                        });
                        m.draft = None;
                        self.say(format!("Unlinked \u{201c}{name}\u{201d}. It now keeps its own copy."), ctx);
                    }
                }
            }
        }
        // Both leave this window; unsaved edits are asked about first.
        if from_file {
            m.then = Some(Then::FromFile);
        } else if let Some(p) = open_file {
            m.then = Some(Then::Open(p));
        }
        if from_file || (m.then.is_some() && m.ask.is_none() && !close) {
            if dirty && m.draft.is_some() {
                m.ask = Some(Ask::Discard(None));
            } else {
                close = true;
            }
        }
        if close {
            match m.then.take() {
                Some(Then::FromFile) => self.pick_qc_file(ctx),
                Some(Then::Open(p)) => self.open_path(std::path::Path::new(&p)),
                None => {}
            }
        }
        if close {
            // The order and read mode stay; the search, filters and ticks don't.
            m = Manage { by_name: m.by_name, read_mode: m.read_mode, ..Default::default() };
            self.qc_manage = false;
        }
        self.qc_man = m;
    }
}
