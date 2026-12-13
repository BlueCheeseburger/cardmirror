//! Flashcards: Create Flashcard From Selection, Manage Flashcards and the
//! review session (`learn-create-ui.ts`, `learn-manage-ui.ts`,
//! `learn-session-ui.ts`). The library is the desktop app's
//! `learn-store.json`, shared with it like quick cards.

use std::path::PathBuf;
use std::time::SystemTime;

use cardmirror_core::learn::{self, Anchor, CardDef, CardState, CardType, Grade, LearnStore, Scope};
use eframe::egui::{self, Key, RichText};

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
    path: Option<PathBuf>,
    mtime: Option<SystemTime>,
    /// The file exists but couldn't be read: set aside before the first write.
    unreadable: bool,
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

/// The desktop's data folder + learn-store.json (next to quick-cards.json).
pub fn store_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CARDMIRROR_LEARN_STORE") {
        return Some(PathBuf::from(p));
    }
    crate::quick_cards::library_path().map(|p| p.with_file_name("learn-store.json"))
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
        let mut ui = LearnUi { path: store_path(), ..Default::default() };
        ui.reload();
        ui
    }

    fn file_mtime(&self) -> Option<SystemTime> {
        self.path.as_ref().and_then(|p| std::fs::metadata(p).ok()).and_then(|m| m.modified().ok())
    }

    /// Read the file again if it changed on disk (the desktop app or
    /// another window wrote it).
    pub fn reload(&mut self) {
        let m = self.file_mtime();
        if m.is_some() && m == self.mtime {
            return;
        }
        self.mtime = m;
        let Some(p) = &self.path else { return };
        match std::fs::read_to_string(p) {
            Ok(text) => match LearnStore::from_json(&text) {
                Ok(s) => {
                    self.store = s;
                    self.unreadable = false;
                }
                Err(_) => self.unreadable = true,
            },
            Err(_) => self.unreadable = false,
        }
        self.generation += 1;
    }

    /// Change the library: re-read first (so another app's cards aren't
    /// lost), apply, write (temp file, then rename).
    pub fn mutate<R>(&mut self, f: impl FnOnce(&mut LearnStore) -> R) -> R {
        self.reload();
        let r = f(&mut self.store);
        self.write();
        self.generation += 1;
        r
    }

    fn write(&mut self) {
        let Some(p) = self.path.clone() else { return };
        if let Some(dir) = p.parent() {
            let _ = std::fs::create_dir_all(dir);
        }
        if self.unreadable {
            // `learn-store-owner.ts`: never overwrite a file we couldn't read.
            let ts = chrono::Utc::now().format("%Y%m%dT%H%M%S");
            let aside = p.with_file_name(format!("learn-store.json.unreadable-{ts}"));
            let _ = std::fs::rename(&p, aside);
            self.unreadable = false;
        }
        let tmp = p.with_extension("json.tmp");
        if std::fs::write(&tmp, self.store.to_json()).is_ok() {
            let _ = std::fs::rename(&tmp, &p);
        }
        self.mtime = self.file_mtime();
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
        let mut open = true;
        let mut submit = false;
        let mut cancel = false;
        egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
            ui.set_width(440.0);
            if let Some(a) = &ed.anchor {
                let snippet: String = a.quote.split_whitespace().collect::<Vec<_>>().join(" ");
                let snippet = if snippet.chars().count() > 90 { format!("{}…", snippet.chars().take(90).collect::<String>()) } else { snippet };
                ui.label(RichText::new(format!("Anchored to: \"{snippet}\"")).small().weak());
            }
            ui.horizontal(|ui| {
                if ui.selectable_label(ed.ty == CardType::Qa, "Q & A").clicked() {
                    ed.ty = CardType::Qa;
                    ed.focus = true;
                }
                if ui.selectable_label(ed.ty == CardType::Cloze, "Cloze").clicked() {
                    ed.ty = CardType::Cloze;
                    ed.focus = true;
                }
            });
            if ed.ty == CardType::Qa {
                ui.label("Question");
                let r = ui.add(egui::TextEdit::multiline(&mut ed.front).desired_rows(2).desired_width(f32::INFINITY));
                if std::mem::take(&mut ed.focus) {
                    r.request_focus();
                }
                ui.label("Answer");
                ui.add(egui::TextEdit::multiline(&mut ed.back).desired_rows(2).desired_width(f32::INFINITY));
            } else {
                ui.label("Cloze sentence — wrap the deletion in {{double braces}}");
                let r = ui.add(egui::TextEdit::multiline(&mut ed.cloze).desired_rows(2).desired_width(f32::INFINITY));
                if std::mem::take(&mut ed.focus) {
                    r.request_focus();
                }
            }
            if !ed.note.is_empty() {
                ui.label(RichText::new(&ed.note).color(egui::Color32::from_rgb(0xC0, 0x40, 0x30)));
            }
            ui.horizontal(|ui| {
                if ui.button("Cancel").clicked() {
                    cancel = true;
                }
                if ui.button(if ed.editing.is_some() { "Save" } else { "Create" }).clicked() {
                    submit = true;
                }
            });
            if ui.input(|i| i.key_pressed(Key::Enter) && i.modifiers.command) {
                submit = true;
            }
            if ui.input(|i| i.key_pressed(Key::Escape)) {
                cancel = true;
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
        let mut open = true;
        let today = today();
        type Act = Box<dyn FnOnce(&mut LearnUi, &mut Vec<LearnAction>)>;
        let action: std::cell::RefCell<Option<Act>> = std::cell::RefCell::new(None);
        let set = |a: Act| *action.borrow_mut() = Some(a);
        // The desktop's Flashcards dialog: centered, a header row (title, card
        // count, New card, Import ... Export, Review all due, close), the
        // filter row, then the list.
        let mut close_now = false;
        egui::Window::new("Flashcards").title_bar(false).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, -40.0]).fixed_size([756.0, 0.0]).open(&mut open).show(ctx, |ui| {
            let st = &self.store;
            let n = st.cards.len();
            let total_all = st.total_count(&Scope::All);
            let due_all = st.due_count(&Scope::All, &today);
            ui.horizontal(|ui| {
                ui.label(crate::chrome::bold("Flashcards").size(15.2));
                ui.label(RichText::new(if n == 1 { "1 card".to_string() } else { format!("{n} cards") }).size(12.5).weak());
                ui.add_space(24.0);
                if ui.button("New card").on_hover_text("Create a flashcard not tied to any document").clicked() {
                    set(Box::new(|l, _| l.open_new()));
                }
                if ui.button("Import").on_hover_text("Add flashcards from a file (never overwrites existing cards)").clicked() {
                    set(Box::new(|l, out| l.import(out)));
                }
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.add(egui::Button::new(RichText::new("\u{d7}").size(20.0)).frame(false)).on_hover_text("Close").clicked() {
                        close_now = true;
                    }
                    let label = if due_all > 0 { format!("Review all due ({due_all})") } else { "Review all due".to_string() };
                    if crate::chrome::primary_button(ui, &label, due_all > 0).clicked() {
                        set(Box::new(|l, _| l.start_session(Scope::All, "Review — all")));
                    }
                    if ui.button("Export").on_hover_text("Save all flashcards to a file").clicked() {
                        set(Box::new(|l, out| l.export(out)));
                    }
                });
            });
            ui.separator();
            ui.horizontal(|ui| {
                let mut show = !self.hide_suspended;
                ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    if ui.checkbox(&mut show, "Show suspended").changed() {
                        self.hide_suspended = !show;
                    }
                    ui.add(egui::TextEdit::singleline(&mut self.filter).hint_text("Filter cards\u{2026}").desired_width(f32::INFINITY));
                });
            });
            if total_all > 0 {
                // The review breakdown: every file and custom deck with cards due.
                let rows = st.review_breakdown(&today);
                if !rows.is_empty() {
                    ui.horizontal_wrapped(|ui| {
                        for r in rows {
                            let name = learn::strip_known_ext(&r.label);
                            if ui.button(format!("{}  {}", r.due, name)).on_hover_text(format!("Review {} ({} due)", r.label, r.due)).clicked() {
                                let title = format!("Review — {name}");
                                set(Box::new(move |l, _| l.start_session(r.scope, &title)));
                            }
                        }
                    });
                }
            }
            ui.separator();
            let st = &self.store;
            if st.cards.is_empty() {
                ui.add_space(14.0);
                ui.vertical_centered(|ui| ui.label(RichText::new("No flashcards yet. Select text in a document and choose Create Flashcard.").weak()));
                ui.add_space(14.0);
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
            egui::ScrollArea::vertical().show(ui, |ui| {
                let row = |ui: &mut egui::Ui, c: &CardDef, shared: bool, unanchored: bool| {
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(if c.ty == CardType::Cloze { "Cloze" } else { "Q&A" }).small().strong());
                        ui.vertical(|ui| {
                            ui.set_width(300.0);
                            ui.label(&c.front);
                            if c.ty == CardType::Qa && !c.back.is_empty() {
                                ui.label(RichText::new(&c.back).weak());
                            }
                        });
                        if shared {
                            ui.label(RichText::new("shared").small().weak()).on_hover_text("Anchored in more than one file (one shared schedule)");
                        }
                        let s = st.schedule(&c.id);
                        let suspended = s.is_some_and(|s| s.state == CardState::Suspended);
                        let state = match s {
                            None => "—".to_string(),
                            Some(_) if suspended => "Suspended".into(),
                            Some(s) if s.state == CardState::New => "New".into(),
                            Some(s) if learn::is_due(s, &today) => "Due".into(),
                            Some(s) => format!("Due {}", s.due_on),
                        };
                        ui.label(RichText::new(state).small());
                        let id = c.id.clone();
                        if unanchored && ui.small_button("Link…").on_hover_text("Link to a file").clicked() {
                            let id = id.clone();
                            set(Box::new(move |l, out| l.link_to_file(&id, out)));
                        }
                        if ui.small_button("Edit").clicked() {
                            let c = c.clone();
                            set(Box::new(move |l, _| l.open_edit(&c)));
                        }
                        if ui.small_button(if suspended { "Resume" } else { "Suspend" }).clicked() {
                            let id = id.clone();
                            set(Box::new(move |l, _| l.mutate(|s| s.set_suspended(&id, !suspended))));
                        }
                        let is_armed = armed.as_deref() == Some(id.as_str());
                        if ui.small_button(if is_armed { "Delete?" } else { "Delete" }).clicked() {
                            set(Box::new(move |l, _| {
                                if is_armed {
                                    l.armed_delete = None;
                                    l.mutate(|s| s.delete_card(&id));
                                } else {
                                    l.armed_delete = Some((id, now_s()));
                                }
                            }));
                        }
                    });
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
                    ui.horizontal(|ui| {
                        ui.label(RichText::new(name).strong());
                        ui.label(RichText::new(if due > 0 { format!("{} · {due} due", cards.len()) } else { cards.len().to_string() }).weak());
                        if due > 0 && ui.small_button("Review").clicked() {
                            let (d, n) = (doc_id.clone(), name.clone());
                            set(Box::new(move |l, _| l.start_session(Scope::File(d), &format!("Review — {n}"))));
                        }
                    });
                    for c in cards {
                        let shared = st.anchors.iter().filter(|a| a.card_id == c.id).count() > 1;
                        row(ui, c, shared, false);
                    }
                    ui.separator();
                }
                let orphans: Vec<&CardDef> = st.cards.iter().filter(|c| !st.anchors.iter().any(|a| a.card_id == c.id) && visible(c)).collect();
                if !orphans.is_empty() {
                    any = true;
                    ui.label(RichText::new(format!("Unanchored  {}", orphans.len())).strong());
                    for c in orphans {
                        row(ui, c, false, true);
                    }
                }
                if !any {
                    ui.label(RichText::new("No cards match the current filter.").weak());
                }
            });
        });
        if close_now {
            open = false;
        }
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
        let mut open = true;
        let (mut reveal, mut grade, mut context, mut close) = (false, None, false, false);
        let title = s.title.clone();
        let keys = self.keys.clone();
        egui::Window::new(title).collapsible(false).resizable(false).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).open(&mut open).show(ctx, |ui| {
            ui.set_width(520.0);
            match &card {
                Some(c) => {
                    ui.label(RichText::new(format!("{} reviewed · {} left", s.reviewed, s.work.len())).small().weak());
                    ui.add_space(12.0);
                    if c.ty == CardType::Cloze {
                        let mut job = egui::text::LayoutJob::default();
                        for (t, del) in learn::cloze_pieces(&c.front) {
                            let mut fmt = egui::TextFormat { font_id: egui::FontId::proportional(20.0), color: ui.visuals().text_color(), ..Default::default() };
                            let text = if del && !s.revealed { "[ … ]".to_string() } else { t };
                            if del {
                                fmt.background = egui::Color32::from_rgba_unmultiplied(0x40, 0x90, 0xF0, 60);
                            }
                            job.append(&text, 0.0, fmt);
                        }
                        ui.label(job);
                    } else {
                        ui.label(RichText::new(&c.front).size(20.0));
                        if s.revealed {
                            ui.separator();
                            ui.label(RichText::new(&c.back).size(18.0));
                        }
                    }
                    ui.add_space(12.0);
                    ui.horizontal(|ui| {
                        if !s.revealed {
                            if ui.button("Show answer").clicked() {
                                reveal = true;
                            }
                            ui.label(RichText::new("Space").small().weak());
                        } else {
                            if ui.button("Forgot  1").clicked() {
                                grade = Some(Grade::Forgot);
                            }
                            if ui.button("Remembered  2").clicked() {
                                grade = Some(Grade::Remembered);
                            }
                            if source.is_some() && ui.button("Show in context  3").clicked() {
                                context = true;
                            }
                        }
                    });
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
                    ui.add_space(12.0);
                    if s.queue_len == 0 {
                        ui.label(RichText::new("Nothing due right now.").size(18.0));
                    } else {
                        ui.label(RichText::new(format!("Reviewed {} {}.", s.reviewed, if s.reviewed == 1 { "card" } else { "cards" })).size(18.0));
                        ui.label(RichText::new(format!("{} remembered · {} to revisit", s.remembered, s.reviewed - s.remembered)).weak());
                    }
                    ui.add_space(12.0);
                    if ui.button("Done").clicked() || keys.contains(&Key::Space) || keys.contains(&Key::Enter) {
                        close = true;
                    }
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
