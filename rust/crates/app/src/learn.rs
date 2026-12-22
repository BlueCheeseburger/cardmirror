//! Flashcards: Create Flashcard From Selection, Manage Flashcards and the
//! review session (`learn-create-ui.ts`, `learn-manage-ui.ts`,
//! `learn-session-ui.ts`). The library is the desktop app's
//! `learn-store.json`, shared with it like quick cards.

use std::path::PathBuf;
use std::time::SystemTime;

use cardmirror_core::learn::{self, Anchor, CardDef, CardState, CardType, Grade, LearnStore, Scope};
use eframe::egui::{self, Key, RichText};

use crate::chrome;
use crate::dlg;
use crate::shared::Library;

/// What the app should do after the windows drew.
pub enum LearnAction {
    /// Open a card's source and select its anchored text.
    ShowInContext { path: PathBuf, anchor: Anchor },
    Say(String),
    /// Write the document id into this file on disk (`stampActiveFileDocId`).
    Stamp { path: PathBuf, doc_id: String },
}

/// The Create / Edit card dialog.
pub struct CardEditor {
    /// Editing this card; None = a new one.
    editing: Option<String>,
    /// New from a selection: where it's anchored (doc id assigned on create).
    anchor: Option<Anchor>,
    ty: CardType,
    front: String,
    back: String,
    cloze: String,
    note: String,
    focus: bool,
}

/// A review in progress.
pub struct Session {
    title: String,
    queue_len: usize,
    work: Vec<String>,
    revealed: bool,
    reviewed: usize,
    remembered: usize,
}

#[derive(Default)]
pub struct LearnUi {
    pub store: LearnStore,
    lib: Option<Library>,
    /// Bumped on every change (the app re-resolves highlights).
    pub generation: u64,
    pub editor: Option<CardEditor>,
    /// Where a card made from a selection goes: (doc id, path, name, format).
    pub pending_doc: Option<(String, Option<String>, String, Option<String>)>,
    pub manage_open: bool,
    filter: String,
    hide_suspended: bool,
    armed_delete: Option<(String, f64)>,
    pub session: Option<Session>,
    /// Keys the review took this frame (before the document could see them).
    keys: Vec<Key>,
}

/// Today in local time, `YYYY-MM-DD` (`localToday`).
pub fn today() -> String {
    chrono::Local::now().format("%Y-%m-%d").to_string()
}

/// Now as JS `toISOString` writes it.
pub fn now_iso() -> String {
    chrono::Utc::now().format("%Y-%m-%dT%H:%M:%S%.3fZ").to_string()
}

fn rng() -> f64 {
    use rand_core::RngCore;
    (rand_core::OsRng.next_u32() as f64) / (u32::MAX as f64 + 1.0)
}

fn now_s() -> f64 {
    SystemTime::now().duration_since(SystemTime::UNIX_EPOCH).map(|d| d.as_secs_f64()).unwrap_or(0.0)
}

impl LearnUi {
    pub fn load() -> LearnUi {
        // Testing hook: CARDMIRROR_LEARN_STORE is the library's own path.
        let lib = match std::env::var_os("CARDMIRROR_LEARN_STORE").map(PathBuf::from) {
            Some(p) => Some(Library::at(p.clone(), p.with_extension("unsaved.json"))),
            None => Library::shared("learn-store.json"),
        };
        let mut ui = LearnUi { lib, ..Default::default() };
        ui.reload();
        ui
    }

    /// Read the library again if it changed on disk (the Electron app or
    /// another window wrote it).
    pub fn reload(&mut self) {
        let Some(l) = &mut self.lib else { return };
        if !l.refresh() {
            return;
        }
        if let Ok(s) = LearnStore::from_json(&l.view().to_string()) {
            self.store = s;
        }
        self.generation += 1;
    }

    /// Cards changed here are waiting for the Electron app to close.
    pub fn waiting(&self) -> bool {
        self.lib.as_ref().is_some_and(Library::waiting)
    }

    /// Change the library: re-read first (so another app's cards aren't
    /// lost), apply, save what changed.
    pub fn mutate<R>(&mut self, f: impl FnOnce(&mut LearnStore) -> R) -> R {
        self.reload();
        let json = |s: &LearnStore| serde_json::to_value(s).unwrap_or_default();
        let before = json(&self.store);
        let r = f(&mut self.store);
        if let Some(l) = &mut self.lib {
            l.change(&before, &json(&self.store));
        }
        self.generation += 1;
        r
    }

    /// Create Flashcard From Selection: the dialog, seeded from the quote.
    pub fn open_create(&mut self, anchor: Anchor, doc: (String, Option<String>, String, Option<String>)) {
        let seed = anchor.quote.trim().to_string();
        self.editor = Some(CardEditor { editing: None, anchor: Some(anchor), ty: CardType::Qa, front: String::new(), back: seed.clone(), cloze: seed, note: String::new(), focus: true });
        self.pending_doc = Some(doc);
    }

    fn open_new(&mut self) {
        self.editor = Some(CardEditor { editing: None, anchor: None, ty: CardType::Qa, front: String::new(), back: String::new(), cloze: String::new(), note: String::new(), focus: true });
        self.pending_doc = None;
    }

    fn open_edit(&mut self, c: &CardDef) {
        let qa = c.ty == CardType::Qa;
        self.editor = Some(CardEditor {
            editing: Some(c.id.clone()),
            anchor: None,
            ty: c.ty.clone(),
            front: if qa { c.front.clone() } else { String::new() },
            back: if qa { c.back.clone() } else { String::new() },
            cloze: if qa { String::new() } else { c.front.clone() },
            note: String::new(),
            focus: true,
        });
    }

    /// A review is up.
    pub fn has_session(&self) -> bool {
        self.session.is_some()
    }

    pub fn start_session(&mut self, scope: Scope, title: &str) {
        self.reload();
        let work = self.store.queue(&scope, &today());
        self.session = Some(Session { title: title.into(), queue_len: work.len(), work, revealed: false, reviewed: 0, remembered: 0 });
    }

    /// While a review is up, it owns the keyboard: take its keys (and keep
    /// typing out of the document underneath). Call before anything else
    /// reads input.
    pub fn take_keys(&mut self, ctx: &egui::Context) {
        self.keys.clear();
        if self.session.is_none() || self.editor.is_some() {
            return;
        }
        self.keys = ctx.input_mut(|i| {
            let keys: Vec<Key> = i.events.iter().filter_map(|e| match e {
                egui::Event::Key { key, pressed: true, .. } => Some(*key),
                _ => None,
            }).collect();
            i.events.retain(|e| !matches!(e, egui::Event::Key { .. } | egui::Event::Text(_) | egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_)));
            keys
        });
    }

    /// Draw whatever is open. Returns what the app should do next.
    pub fn ui(&mut self, ctx: &egui::Context) -> Vec<LearnAction> {
        let mut out = Vec::new();
        if self.manage_open {
            self.manage_window(ctx, &mut out);
        }
        if self.session.is_some() {
            self.session_window(ctx, &mut out);
        }
        if self.editor.is_some() {
            self.editor_window(ctx, &mut out);
        }
        out
    }

    fn editor_window(&mut self, ctx: &egui::Context, out: &mut Vec<LearnAction>) {
        let Some(ed) = self.editor.as_mut() else { return };
        let title = if ed.editing.is_some() { "Edit flashcard" } else { "New flashcard" };
        let mut submit = false;
        let mut cancel = false;
        let ((), open) = dlg::form(ctx, "flashcard", title, 520.0, |ui| {
            let t = chrome::tokens_ui(ui);
            if let Some(a) = &ed.anchor {
                let snippet: String = a.quote.split_whitespace().collect::<Vec<_>>().join(" ");
                let snippet = if snippet.chars().count() > 90 { format!("{}…", snippet.chars().take(90).collect::<String>()) } else { snippet };
                let r = ui
                    .horizontal(|ui| {
                        ui.add_space(4.0);
                        ui.add(egui::Label::new(RichText::new(format!("Anchored to: \"{snippet}\"")).size(12.8).italics().color(t.text_muted)).wrap());
                    })
                    .response
                    .rect;
                ui.painter().rect_filled(egui::Rect::from_min_size(r.min, egui::vec2(2.0, r.height())), 0.0, t.border_soft);
            }
            if let Some(i) = dlg::segments(ui, usize::from(ed.ty == CardType::Cloze), &["Q & A", "Cloze"]) {
                ed.ty = if i == 0 { CardType::Qa } else { CardType::Cloze };
                ed.focus = true;
            }
            if ed.ty == CardType::Qa {
                dlg::field(ui, "Question");
                let r = dlg::area(ui, &mut ed.front, "", 2);
                if std::mem::take(&mut ed.focus) {
                    r.request_focus();
                }
                dlg::field(ui, "Answer");
                dlg::area(ui, &mut ed.back, "", 2);
            } else {
                dlg::field(ui, "Cloze sentence — wrap the deletion in {{double braces}}");
                let r = dlg::area(ui, &mut ed.cloze, "", 3);
                if std::mem::take(&mut ed.focus) {
                    r.request_focus();
                }
            }
            if !ed.note.is_empty() {
                dlg::error(ui, &ed.note);
            }
            dlg::footer(ui, |ui| {
                submit = dlg::primary(ui, if ed.editing.is_some() { "Save" } else { "Create" }, true, false).clicked();
                cancel = dlg::btn(ui, "Cancel").clicked();
            });
            if ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers.command) {
                submit = true;
            }
        });
        if !open || cancel {
            self.editor = None;
            self.pending_doc = None;
            return;
        }
        if !submit {
            return;
        }
        let ed = self.editor.as_mut().unwrap();
        let (ty, front, back) = if ed.ty == CardType::Qa {
            let (f, b) = (ed.front.trim().to_string(), ed.back.trim().to_string());
            if f.is_empty() || b.is_empty() {
                ed.note = "A Q&A card needs both a question and an answer.".into();
                return;
            }
            (CardType::Qa, f, b)
        } else {
            let s = ed.cloze.trim().to_string();
            if !learn::has_cloze(&s) {
                ed.note = "Mark the deletion by wrapping it in {{double braces}}.".into();
                return;
            }
            (CardType::Cloze, s, String::new())
        };
        let ed = self.editor.take().unwrap();
        let id = ed.editing.clone().unwrap_or_else(cardmirror_core::new_heading_id);
        let card = CardDef { id: id.clone(), ty, front, back };
        let doc = self.pending_doc.take();
        let today = today();
        let stamp = doc.as_ref().and_then(|(d, p, _, _)| p.as_ref().map(|p| (PathBuf::from(p), d.clone())));
        self.mutate(|s| {
            s.upsert_card(card, &today);
            if let (Some(a), Some((doc_id, path, name, format))) = (ed.anchor, doc) {
                s.set_anchor(&id, &doc_id, Some(a));
                s.register_doc(&doc_id, path.as_deref(), &name, format.as_deref());
            }
        });
        if let Some((path, doc_id)) = stamp {
            out.push(LearnAction::Stamp { path, doc_id });
        }
        if ed.editing.is_none() {
            out.push(LearnAction::Say("Flashcard created.".into()));
        }
    }

    fn manage_window(&mut self, ctx: &egui::Context, out: &mut Vec<LearnAction>) {
        self.reload();
        let today = today();
        type Act = Box<dyn FnOnce(&mut LearnUi, &mut Vec<LearnAction>)>;
        let action: std::cell::RefCell<Option<Act>> = std::cell::RefCell::new(None);
        let set = |a: Act| *action.borrow_mut() = Some(a);
        let t = chrome::tokens(ctx);
        let waiting = self.waiting();
        let st = &self.store;
        let n = st.cards.len();
        let total_all = st.total_count(&Scope::All);
        let due_all = st.due_count(&Scope::All, &today);
        // Right to left: beside the × first.
        let head = |ui: &mut egui::Ui| {
            let label = if due_all > 0 { format!("Review all due ({due_all})") } else { "Review all due".to_string() };
            if dlg::head_btn(ui, &label, due_all > 0, true).clicked() {
                set(Box::new(|l, _| l.start_session(Scope::All, "Review — all")));
            }
            if dlg::head_btn(ui, "Export", true, false).on_hover_text("Save all flashcards to a file").clicked() {
                set(Box::new(|l, out| l.export(out)));
            }
            if dlg::head_btn(ui, "Import", true, false).on_hover_text("Add flashcards from a file (never overwrites existing cards)").clicked() {
                set(Box::new(|l, out| l.import(out)));
            }
            if dlg::head_btn(ui, "New card", true, false).on_hover_text("Create a flashcard not tied to any document").clicked() {
                set(Box::new(|l, _| l.open_new()));
            }
            ui.add_space(8.0);
            ui.label(RichText::new(if n == 1 { "1 card".to_string() } else { format!("{n} cards") }).size(12.8).color(t.text_muted));
        };
        let ((), open) = dlg::sheet(ctx, "flashcards", "Flashcards", 15.2, dlg::wide(ctx, 760.0, 620.0), head, |ui| {
            dlg::strip(ui, egui::Margin::symmetric(16, 9), true, egui::Color32::TRANSPARENT, |ui| {
                if waiting {
                    dlg::blurb(ui, crate::shared::WAITING);
                }
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 30.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    let mut show = !self.hide_suspended;
                    if dlg::tick(ui, &mut show, "Show suspended").changed() {
                        self.hide_suspended = !show;
                    }
                    let w = ui.available_width() - 20.0;
                    dlg::input(ui, &mut self.filter, "Filter cards\u{2026}", w);
                });
                // The review breakdown: every file and custom deck with cards due.
                let rows = if total_all > 0 { st.review_breakdown(&today) } else { Vec::new() };
                if !rows.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        ui.spacing_mut().item_spacing = egui::vec2(6.0, 5.0);
                        for r in rows {
                            let name = learn::strip_known_ext(&r.label);
                            if dlg::head_btn(ui, &format!("{}  {}", r.due, name), true, false).on_hover_text(format!("Review {} ({} due)", r.label, r.due)).clicked() {
                                let title = format!("Review — {name}");
                                set(Box::new(move |l, _| l.start_session(r.scope, &title)));
                            }
                        }
                    });
                }
            });
            let st = &self.store;
            if st.cards.is_empty() {
                ui.add_space(32.0);
                ui.vertical_centered(|ui| ui.label(RichText::new("No flashcards yet. Select text in a document and choose Create Flashcard.").size(14.4).color(t.text_muted)));
                return;
            }
            let tokens: Vec<String> = self.filter.to_lowercase().split_whitespace().map(str::to_string).collect();
            let visible = |c: &CardDef| {
                let hay = format!("{}\n{}", c.front, c.back).to_lowercase();
                tokens.iter().all(|t| hay.contains(t)) && !(self.hide_suspended && st.schedule(&c.id).is_some_and(|s| s.state == CardState::Suspended))
            };
            // Group by file (`renderList`), then the unanchored ones.
            let mut docs: Vec<(String, String)> = Vec::new();
            for a in &st.anchors {
                if !docs.iter().any(|(d, _)| *d == a.doc_id) {
                    docs.push((a.doc_id.clone(), st.doc(&a.doc_id).map_or("Untitled".into(), |d| d.last_name.clone())));
                }
            }
            docs.sort_by(|a, b| a.1.cmp(&b.1));
            let mut any = false;
            let armed = self.armed_delete.clone().filter(|(_, t)| now_s() - t < 3.0).map(|(id, _)| id);
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                egui::Frame::new().inner_margin(egui::Margin::symmetric(8, 6)).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 0.0;
                    let row = |ui: &mut egui::Ui, c: &CardDef, shared: bool, unanchored: bool| {
                        let two = c.ty == CardType::Qa && !c.back.is_empty();
                        let (r, resp) = ui.allocate_exact_size(egui::vec2(ui.available_width(), if two { 48.0 } else { 34.0 }), egui::Sense::hover());
                        if resp.contains_pointer() {
                            ui.painter().rect_filled(r, 6.0, t.hover);
                        }
                        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(&c.id).max_rect(r.shrink2(egui::vec2(9.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
                        let ui = &mut ui;
                        ui.spacing_mut().item_spacing.x = 3.0;
                        let s = st.schedule(&c.id);
                        let suspended = s.is_some_and(|s| s.state == CardState::Suspended);
                        let id = c.id.clone();
                        let is_armed = armed.as_deref() == Some(id.as_str());
                        if dlg::row_btn(ui, if is_armed { "Delete?" } else { "Delete" }, is_armed).clicked() {
                            let id = id.clone();
                            set(Box::new(move |l, _| {
                                if is_armed {
                                    l.armed_delete = None;
                                    l.mutate(|s| s.delete_card(&id));
                                } else {
                                    l.armed_delete = Some((id, now_s()));
                                }
                            }));
                        }
                        if dlg::row_btn(ui, if suspended { "Resume" } else { "Suspend" }, false).clicked() {
                            let id = id.clone();
                            set(Box::new(move |l, _| l.mutate(|s| s.set_suspended(&id, !suspended))));
                        }
                        if dlg::row_btn(ui, "Edit", false).clicked() {
                            let c = c.clone();
                            set(Box::new(move |l, _| l.open_edit(&c)));
                        }
                        if unanchored && dlg::row_btn(ui, "Link…", false).on_hover_text("Link to a file").clicked() {
                            set(Box::new(move |l, out| l.link_to_file(&id, out)));
                        }
                        ui.add_space(6.0);
                        let (state, color) = match s {
                            None => ("—".to_string(), t.text_muted),
                            Some(_) if suspended => ("Suspended".into(), t.warning),
                            Some(s) if s.state == CardState::New => ("New".into(), t.text_muted),
                            Some(s) if learn::is_due(s, &today) => ("Due".into(), t.accent),
                            Some(s) => (format!("Due {}", s.due_on), t.text_muted),
                        };
                        ui.label(if color == t.accent { chrome::bold(state) } else { RichText::new(state) }.size(11.5).color(color));
                        if shared {
                            ui.add_space(6.0);
                            dlg::badge(ui, "shared", 8).on_hover_text("Anchored in more than one file (one shared schedule)");
                        }
                        ui.add_space(8.0);
                        // The card's words take what is left.
                        let left = ui.available_rect_before_wrap();
                        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt("words").max_rect(left).layout(egui::Layout::left_to_right(egui::Align::Center)));
                        dlg::badge(&mut ui, if c.ty == CardType::Cloze { "Cloze" } else { "Q&A" }, 3);
                        let x = ui.cursor().min.x + 8.0;
                        let p = ui.painter();
                        let line = |text: &str, px: f32, color, y: f32| {
                            let g = p.layout_job(chrome::css_job(&text.split_whitespace().collect::<Vec<_>>().join(" "), px, egui::FontFamily::Proportional, color, 0.0, left.max.x - x));
                            p.galley(egui::pos2(x, y - g.size().y / 2.0), g, color);
                        };
                        if two {
                            line(&c.front, 14.1, t.text, r.center().y - 8.5);
                            line(&c.back, 12.5, t.text_muted, r.center().y + 9.5);
                        } else {
                            line(&c.front, 14.1, t.text, r.center().y);
                        }
                    };
                    // A file's name, its count and Review, over a faint rule.
                    let group = |ui: &mut egui::Ui, name: &str, meta: &str, review: bool| -> bool {
                        ui.add_space(6.0);
                        let (r, _) = ui.allocate_exact_size(egui::vec2(ui.available_width(), 30.0), egui::Sense::hover());
                        ui.painter().hline(r.x_range(), r.max.y - 0.5, egui::Stroke::new(1.0_f32, t.border_soft));
                        let mut ui = ui.new_child(egui::UiBuilder::new().id_salt(("group", name)).max_rect(r.shrink2(egui::vec2(9.0, 0.0))).layout(egui::Layout::right_to_left(egui::Align::Center)));
                        let hit = review && chrome::small_button(&mut ui, "Review", 12.0, None, 0.0).clicked();
                        ui.label(RichText::new(meta).size(12.0).color(t.text_muted));
                        let w = ui.available_width() - 8.0;
                        let g = ui.fonts(|f| f.layout_job(chrome::css_job(name, 13.6, chrome::bold_family(), t.text, 0.0, w)));
                        ui.painter().galley(egui::pos2(r.min.x + 9.0, r.center().y - g.size().y / 2.0), g, t.text);
                        hit
                    };
                    for (doc_id, name) in &docs {
                        let mut ids: Vec<&str> = st.anchors_for_doc(doc_id).map(|a| a.card_id.as_str()).collect();
                        ids.dedup();
                        let cards: Vec<&CardDef> = ids.iter().filter_map(|id| st.card(id)).filter(|c| visible(c)).collect();
                        if cards.is_empty() {
                            continue;
                        }
                        any = true;
                        let due = st.due_count(&Scope::File(doc_id.clone()), &today);
                        let meta = if due > 0 { format!("{} · {due} due", cards.len()) } else { cards.len().to_string() };
                        if group(ui, name, &meta, due > 0) {
                            let (d, n) = (doc_id.clone(), name.clone());
                            set(Box::new(move |l, _| l.start_session(Scope::File(d), &format!("Review — {n}"))));
                        }
                        ui.push_id(doc_id, |ui| {
                            for c in cards {
                                let shared = st.anchors.iter().filter(|a| a.card_id == c.id).count() > 1;
                                row(ui, c, shared, false);
                            }
                        });
                    }
                    let orphans: Vec<&CardDef> = st.cards.iter().filter(|c| !st.anchors.iter().any(|a| a.card_id == c.id) && visible(c)).collect();
                    if !orphans.is_empty() {
                        any = true;
                        group(ui, "Unanchored", &orphans.len().to_string(), false);
                        for c in orphans {
                            row(ui, c, false, true);
                        }
                    }
                    if !any {
                        ui.add_space(26.0);
                        ui.vertical_centered(|ui| ui.label(RichText::new("No cards match the current filter.").size(14.4).color(t.text_muted)));
                    }
                });
            });
        });
        if !open {
            self.manage_open = false;
        }
        if let Some(a) = action.into_inner() {
            a(self, out);
        }
    }

    /// Link an unanchored card to a file (`linkCardToFile`): the file keeps
    /// or gets a document id (stamped on disk), and the card belongs to it
    /// without a text anchor.
    fn link_to_file(&mut self, card_id: &str, out: &mut Vec<LearnAction>) {
        let Some(p) = rfd::FileDialog::new().add_filter("CardMirror & Word documents", &["cmir", "docx"]).pick_file() else { return };
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let lower = name.to_lowercase();
        let docx = lower.ends_with(".docx");
        if !docx && !lower.ends_with(".cmir") {
            out.push(LearnAction::Say("Pick a .cmir or .docx file to link.".into()));
            return;
        }
        let Ok(bytes) = std::fs::read(&p) else {
            out.push(LearnAction::Say(format!("Couldn’t link to “{name}”.")));
            return;
        };
        let doc_id = match cardmirror_core::docid::read_doc_id(&bytes, docx) {
            Some(id) => id,
            None => {
                let id = cardmirror_core::new_heading_id();
                let ok = cardmirror_core::docid::stamp_doc_id(&bytes, docx, &id).ok().is_some_and(|b| {
                    let tmp = p.with_extension("cm-stamp.tmp");
                    std::fs::write(&tmp, b).is_ok() && std::fs::rename(&tmp, &p).is_ok()
                });
                if !ok {
                    out.push(LearnAction::Say(format!("Couldn’t link to “{name}”.")));
                    return;
                }
                id
            }
        };
        let path = p.to_string_lossy().into_owned();
        let format = if docx { "docx" } else { "cmir" };
        let card = card_id.to_string();
        self.mutate(|s| {
            s.register_doc(&doc_id, Some(&path), &name, Some(format));
            s.set_anchor(&card, &doc_id, None);
        });
        out.push(LearnAction::Say(format!("Linked to “{name}”.")));
    }

    fn export(&mut self, out: &mut Vec<LearnAction>) {
        let cards = self.store.export_cards();
        if cards.is_empty() {
            out.push(LearnAction::Say("No flashcards to export.".into()));
            return;
        }
        let json = serde_json::to_string_pretty(&serde_json::json!({ "version": 1, "cards": cards })).unwrap_or_default();
        if let Some(p) = rfd::FileDialog::new().add_filter("JSON", &["json"]).set_file_name("cardmirror-flashcards.json").save_file() {
            match std::fs::write(&p, json) {
                Ok(()) => out.push(LearnAction::Say(format!("Exported {} flashcards.", cards.len()))),
                Err(e) => out.push(LearnAction::Say(format!("Couldn't save: {e}"))),
            }
        }
    }

    fn import(&mut self, out: &mut Vec<LearnAction>) {
        let Some(p) = rfd::FileDialog::new().add_filter("JSON", &["json"]).pick_file() else { return };
        let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let Ok(text) = std::fs::read_to_string(&p) else {
            out.push(LearnAction::Say(format!("Couldn't read “{name}” as JSON.")));
            return;
        };
        let today = today();
        let r = self.mutate(|s| s.import_json(&text, &today, &mut || cardmirror_core::new_heading_id()));
        out.push(LearnAction::Say(match r {
            Err("not JSON") => format!("Couldn't read “{name}” as JSON."),
            Err(_) => format!("“{name}” doesn't look like a flashcard export."),
            Ok(0) => "No importable flashcards found in that file.".into(),
            Ok(n) => format!("Added {n} flashcard{}.", if n == 1 { "" } else { "s" }),
        }));
    }

    /// Where to show a card in context: its first anchored file with a known path.
    fn source(&self, card_id: &str) -> Option<(PathBuf, Anchor)> {
        self.store.anchors.iter().filter(|a| a.card_id == card_id).find_map(|a| {
            let anchor = a.anchor.clone()?;
            let path = self.store.doc(&a.doc_id)?.known_paths.first()?.clone();
            Some((PathBuf::from(path), anchor))
        })
    }

    fn session_window(&mut self, ctx: &egui::Context, out: &mut Vec<LearnAction>) {
        let today = today();
        // Skip cards deleted meanwhile.
        if let Some(s) = self.session.as_mut() {
            while s.work.first().is_some_and(|id| self.store.card(id).is_none()) {
                s.work.remove(0);
            }
        }
        let s = self.session.as_ref().unwrap();
        let card = s.work.first().and_then(|id| self.store.card(id)).cloned();
        let source = card.as_ref().and_then(|c| self.source(&c.id));
        let (mut reveal, mut grade, mut context, mut close) = (false, None, false, false);
        let title = s.title.clone();
        let keys = self.keys.clone();
        let t = chrome::tokens(ctx);
        let progress = |ui: &mut egui::Ui| {
            if card.is_some() {
                ui.label(RichText::new(format!("{} reviewed · {} left", s.reviewed, s.work.len())).size(12.8).color(t.text_muted));
            }
        };
        let ((), open) = dlg::bulk_in(ctx, "review", &title, 640.0, false, progress, |ui| {
            let centered = |ui: &mut egui::Ui, job: egui::text::LayoutJob| {
                ui.vertical_centered(|ui| ui.add(egui::Label::new(job).wrap()));
            };
            let words = |text: &str, px: f32, color| {
                let mut j = egui::text::LayoutJob::simple(text.into(), egui::FontId::proportional(px), color, f32::INFINITY);
                j.halign = egui::Align::Center;
                j
            };
            ui.spacing_mut().item_spacing.y = 0.0;
            match &card {
                Some(c) => {
                    ui.add_space(14.0);
                    if c.ty == CardType::Cloze {
                        let mut job = egui::text::LayoutJob { halign: egui::Align::Center, ..Default::default() };
                        for (text, del) in learn::cloze_pieces(&c.front) {
                            let mut fmt = egui::TextFormat { font_id: egui::FontId::proportional(18.4), color: t.text, ..Default::default() };
                            let text = if del && !s.revealed { "[ … ]".to_string() } else { text };
                            if del {
                                fmt.font_id.family = chrome::bold_family();
                                if s.revealed {
                                    fmt.background = chrome::mix(t.warning, t.bg, 0.22);
                                } else {
                                    fmt.color = t.accent;
                                }
                            }
                            job.append(&text, 0.0, fmt);
                        }
                        centered(ui, job);
                    } else {
                        centered(ui, words(&c.front, 18.4, t.text));
                        if s.revealed {
                            ui.add_space(18.0);
                            dlg::rule(ui);
                            ui.add_space(18.0);
                            centered(ui, words(&c.back, 16.8, t.text));
                        }
                    }
                    ui.add_space(24.0);
                    dlg::rule(ui);
                    ui.add_space(14.0);
                    let grades: &[(&str, &str)] = &[("Forgot", "1"), ("Remembered", "2"), ("Show in context", "3")];
                    if !s.revealed {
                        ui.vertical_centered(|ui| {
                            reveal = dlg::big_btn(ui, "Show answer", "Space", 170.0, true).clicked();
                        });
                    } else {
                        let show = if source.is_some() { grades } else { &grades[..2] };
                        let w = 170.0;
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.add_space((ui.available_width() - w * show.len() as f32 - 10.0 * (show.len() - 1) as f32).max(0.0) / 2.0);
                            for (i, (name, key)) in show.iter().enumerate() {
                                if dlg::big_btn(ui, name, key, w, false).clicked() {
                                    match i {
                                        0 => grade = Some(Grade::Forgot),
                                        1 => grade = Some(Grade::Remembered),
                                        _ => context = true,
                                    }
                                }
                            }
                        });
                    }
                    let k = |x: Key| keys.contains(&x);
                    let go = k(Key::Space) || k(Key::Enter);
                    if !s.revealed {
                        reveal |= go;
                    } else if k(Key::Num1) {
                        grade = Some(Grade::Forgot);
                    } else if k(Key::Num2) || go {
                        grade = Some(Grade::Remembered);
                    } else if k(Key::Num3) && source.is_some() {
                        context = true;
                    }
                }
                None => {
                    ui.add_space(20.0);
                    if s.queue_len == 0 {
                        centered(ui, words("Nothing due right now.", 16.8, t.text));
                    } else {
                        centered(ui, words(&format!("Reviewed {} {}.", s.reviewed, if s.reviewed == 1 { "card" } else { "cards" }), 16.8, t.text));
                        ui.add_space(6.0);
                        centered(ui, words(&format!("{} remembered · {} to revisit", s.remembered, s.reviewed - s.remembered), 13.6, t.text_muted));
                    }
                    ui.add_space(20.0);
                    ui.vertical_centered(|ui| {
                        close = dlg::big_btn(ui, "Done", "", 120.0, true).clicked() || keys.contains(&Key::Space) || keys.contains(&Key::Enter);
                    });
                    ui.add_space(4.0);
                }
            }
            if keys.contains(&Key::Escape) {
                close = true;
            }
        });
        if !open || close {
            self.session = None;
            return;
        }
        if reveal {
            self.session.as_mut().unwrap().revealed = true;
        }
        if context {
            if let Some((path, anchor)) = source {
                self.session = None;
                self.manage_open = false;
                out.push(LearnAction::ShowInContext { path, anchor });
            }
            return;
        }
        if let Some(g) = grade {
            let id = self.session.as_mut().unwrap().work.remove(0);
            let now = now_iso();
            let r = rng();
            let retry = self.mutate(|st| st.grade(&id, g, &today, &now, r));
            let s = self.session.as_mut().unwrap();
            s.reviewed += 1;
            if g == Grade::Remembered {
                s.remembered += 1;
            }
            if retry {
                s.work.push(id);
            }
            s.revealed = false;
        }
    }

    /// The anchored ranges of this document's cards, resolved now.
    /// Where this document's anchored private notes are now.
    pub fn note_ranges_for(&self, doc: &cardmirror_core::Doc) -> Vec<(cardmirror_core::Pos, cardmirror_core::Pos)> {
        let Some(id) = doc.doc_id.as_deref() else { return Vec::new() };
        let anchors: Vec<Anchor> = self.store.notes_for_doc(id).into_iter().filter_map(|n| n.anchor).collect();
        if anchors.is_empty() {
            return Vec::new();
        }
        let flat = learn::flatten(doc);
        anchors.iter().filter_map(|a| learn::resolve(&flat, a)).map(|(a, b, _)| (a, b)).collect()
    }

    /// Where this document's AI questions are anchored now.
    pub fn ai_thread_ranges_for(&self, doc: &cardmirror_core::Doc) -> Vec<(cardmirror_core::Pos, cardmirror_core::Pos)> {
        let Some(id) = doc.doc_id.as_deref() else { return Vec::new() };
        let anchors: Vec<Anchor> = self.store.ai_threads_for_doc(id).into_iter().filter_map(|n| n.anchor).collect();
        if anchors.is_empty() {
            return Vec::new();
        }
        let flat = learn::flatten(doc);
        anchors.iter().filter_map(|a| learn::resolve(&flat, a)).map(|(a, b, _)| (a, b)).collect()
    }

    /// The flashcard editor, filled in by the AI from a thread (Convert to Flashcard).
    pub fn open_create_with(&mut self, anchor: Anchor, doc: (String, Option<String>, String, Option<String>), cloze: bool, front: String, back: String) {
        self.editor = Some(CardEditor {
            editing: None,
            anchor: Some(anchor),
            ty: if cloze { CardType::Cloze } else { CardType::Qa },
            front: if cloze { String::new() } else { front.clone() },
            back: if cloze { String::new() } else { back },
            cloze: if cloze { front } else { String::new() },
            note: String::new(),
            focus: true,
        });
        self.pending_doc = Some(doc);
    }

    pub fn ranges_for(&self, doc: &cardmirror_core::Doc) -> Vec<(cardmirror_core::Pos, cardmirror_core::Pos)> {
        let Some(id) = doc.doc_id.as_deref() else { return Vec::new() };
        let anchors: Vec<&Anchor> = self.store.anchors_for_doc(id).filter_map(|a| a.anchor.as_ref()).collect();
        if anchors.is_empty() {
            return Vec::new();
        }
        let flat = learn::flatten(doc);
        anchors.into_iter().filter_map(|a| learn::resolve(&flat, a)).map(|(a, b, _)| (a, b)).collect()
    }
}
