//! The Home screen (`home-screen.ts`) and what feeds it: recent files, recently
//! closed workspaces, the last workspace (every window's documents when the app
//! last ended) and the layout saved on purpose. The rules are in
//! `core/src/home.rs`; this keeps the record on disk, reports each window's
//! documents to it, reopens saved windows, and draws the screen.
//!
//! The record is one file (`home.json` beside the settings, or
//! `CARDMIRROR_HOME_STORE`). It is written as windows change, so a crash still
//! leaves the last workspace to offer; at launch the previous session's record
//! is folded into the last workspace (`rolloverLastWorkspace`).

use std::collections::BTreeSet;
use std::path::PathBuf;

use cardmirror_core::home::{self as hm, HomeData, RecentWorkspaceDoc, Snapshot, WorkspaceDoc, WorkspaceWindow};
use eframe::egui::{self, Key, Modifiers, RichText};

use super::windows::Win;
use super::{App, Format, Tab};

const OFF_MESSAGE: &str = "Turn on \"Remember my last workspace\" (Settings → Workspace) first.";

fn now() -> u64 {
    crate::reading::now_ms().max(0) as u64
}

pub(super) fn home_path() -> Option<PathBuf> {
    if let Some(p) = std::env::var_os("CARDMIRROR_HOME_STORE") {
        return Some(PathBuf::from(p));
    }
    eframe::storage_dir("CardMirror").map(|d| d.join("home.json"))
}

fn format_word(f: Format) -> &'static str {
    match f {
        Format::Docx => "docx",
        Format::Cmir => "cmir",
    }
}

/// The documents of a window that can be reopened (those with a file).
fn window_docs(tabs: &[Tab], slot_of: &std::collections::HashMap<u64, usize>, panes: bool) -> Vec<WorkspaceDoc> {
    tabs.iter()
        .filter_map(|t| {
            let path = t.path.as_ref()?.to_string_lossy().into_owned();
            Some(WorkspaceDoc { path, filename: t.title.clone(), format: Some(format_word(t.format).into()), slot: if panes { slot_of.get(&t.uid).map(|s| *s as u8) } else { None } })
        })
        .collect()
}

fn recent_docs(tabs: &[Tab]) -> Vec<RecentWorkspaceDoc> {
    tabs.iter().filter_map(|t| Some(RecentWorkspaceDoc { path: t.path.as_ref()?.to_string_lossy().into_owned(), filename: t.title.clone(), format: Some(format_word(t.format).into()) })).collect()
}

fn key_of(id: u64) -> String {
    format!("w{id}")
}

/// What a click on the screen asks for (applied after it is drawn).
enum Act {
    Back,
    New,
    Open,
    Compare,
    Clean,
    QuickCards,
    ReviewAll,
    ManageFlashcards,
    Settings,
    OpenRecent(String),
    OpenRecentWorkspace(Vec<RecentWorkspaceDoc>),
    ForgetRecentWorkspace(String),
    ClearRecents,
    ReopenWindows(Vec<WorkspaceWindow>),
    ForgetLast,
    ForgetLayout,
    Resume(crate::sessions::SessionRecord),
    ForgetSession(String, bool),
    AskForgetSession(String),
    Review(cardmirror_core::learn::Scope, String),
}

impl App {
    // ---------- the record ----------

    /// Read the record and fold the previous session's into the last workspace.
    pub(super) fn load_home(&mut self) {
        self.home_data = home_path().and_then(|p| std::fs::read_to_string(p).ok()).map(|s| HomeData::from_json(&s)).unwrap_or_default();
        self.home_data.rollover(!self.settings.no_last_workspace, now());
        self.save_home();
    }

    fn save_home(&mut self) {
        let json = self.home_data.to_json();
        if json == self.home_json {
            return;
        }
        if let Some(p) = home_path() {
            if let Some(dir) = p.parent() {
                let _ = std::fs::create_dir_all(dir);
            }
            let tmp = p.with_extension("json.tmp");
            if std::fs::write(&tmp, &json).is_ok() && std::fs::rename(&tmp, &p).is_ok() {
                self.home_json = json;
            }
        }
    }

    /// Report every window's documents to the record when they change, and
    /// write it out (at most about once a second).
    pub(super) fn home_tick(&mut self, ctx: &egui::Context) {
        let enabled = !self.settings.no_last_workspace;
        let panes = self.settings.workspace;
        let mut sig = String::new();
        let mut windows: Vec<(u64, Option<String>, Vec<WorkspaceDoc>)> = vec![(self.win_id, self.win_name.clone(), window_docs(&self.tabs, &self.slot_of, panes))];
        for w in &self.others {
            windows.push((w.id, w.name.clone(), window_docs(&w.tabs, &w.slot_of, panes)));
        }
        for (id, name, docs) in &windows {
            sig.push_str(&format!("{id}|{}|", name.as_deref().unwrap_or("")));
            for d in docs {
                sig.push_str(&format!("{}:{:?};", d.path, d.slot));
            }
            sig.push('\n');
        }
        sig.push_str(&format!("{panes}{enabled}"));
        if sig != self.home_sig {
            self.home_sig = sig;
            let t = now();
            for (id, name, docs) in &windows {
                self.home_data.report_window(enabled, &key_of(*id), panes, name.as_deref(), docs, t);
            }
        }
        let time = ctx.input(|i| i.time);
        if time - self.home_saved_at > 1.0 {
            self.home_saved_at = time;
            self.save_home();
        }
    }

    /// A window went away: its documents join the recents, and its record is
    /// marked closed so the end-of-session fold can still offer it.
    pub(super) fn record_window_closed(&mut self, id: u64, tabs: &[Tab]) {
        let docs = recent_docs(tabs);
        if docs.is_empty() {
            self.home_data.forget_window(&key_of(id));
            return;
        }
        let t = now();
        self.home_data.mark_window_closed(&key_of(id), t);
        self.home_data.record_closed_docs(&docs, t);
        self.home_data.record_recent_workspace(&docs, t);
    }

    /// The app is quitting: stamp it, list every window's documents as recent,
    /// and write the record.
    pub(super) fn home_on_exit(&mut self) {
        let t = now();
        self.home_data.mark_app_quitting(t);
        let mut all: Vec<Vec<RecentWorkspaceDoc>> = vec![recent_docs(&self.tabs)];
        all.extend(self.others.iter().map(|w| recent_docs(&w.tabs)));
        for docs in all {
            self.home_data.record_closed_docs(&docs, t);
            self.home_data.record_recent_workspace(&docs, t);
        }
        self.save_home();
    }

    pub(super) fn record_opened(&mut self, path: &std::path::Path, title: &str, format: Format) {
        self.home_data.record_recent(&path.to_string_lossy(), title, Some(format_word(format)), now());
    }

    // ---------- commands ----------

    /// Go to Home Screen: over the document, unless there is only a blank one.
    pub(super) fn go_home(&mut self) {
        let blank = self.tabs.len() == 1 && self.tabs[0].path.is_none() && !self.tabs[0].editor.dirty && self.tabs[0].editor.doc.plain_text().is_empty();
        self.show_home(!blank);
    }

    pub(super) fn show_home(&mut self, can_return: bool) {
        self.home_open = true;
        self.home_can_return = can_return;
        self.home_tabs = self.tabs.iter().map(|t| t.uid).collect();
    }

    /// Save Current Layout (the `saveWorkspace` command and the ribbon menu).
    pub(super) fn save_current_layout(&mut self, ctx: &egui::Context) {
        if self.settings.no_last_workspace {
            self.say(OFF_MESSAGE, ctx);
            return;
        }
        // Make sure the record is current (this frame's changes included).
        self.home_sig.clear();
        self.home_tick(ctx);
        match self.home_data.save_layout_now(true, now()) {
            None => self.say("Nothing to save — no saved documents are open.", ctx),
            Some(s) => {
                let (w, d) = (s.windows.len(), s.docs.len());
                self.save_home();
                self.say(format!("Layout saved: {w} {}, {d} {}. It stays on the Home screen under Last workspace.", if w == 1 { "window" } else { "windows" }, if d == 1 { "document" } else { "documents" }), ctx);
            }
        }
    }

    /// Reopen Last Workspace.
    pub(super) fn reopen_last_workspace(&mut self, ctx: &egui::Context) {
        if self.settings.no_last_workspace {
            self.say(OFF_MESSAGE, ctx);
            return;
        }
        let Some(snap) = self.home_data.last_workspace(true).cloned() else {
            self.say("No saved workspace yet.", ctx);
            return;
        };
        if self.restore_snapshot(&snap, ctx) == 0 {
            self.say("Every document in that workspace is already open.", ctx);
        }
    }

    fn restore_snapshot(&mut self, snap: &Snapshot, ctx: &egui::Context) -> usize {
        snap.windows.iter().map(|w| self.restore_window(w, ctx)).sum()
    }

    /// Reopen one saved window (`restoreWorkspaceWindow`): its documents go in
    /// this window while it holds only a blank one, else in a window of their
    /// own carrying the name it had. Documents already open anywhere are
    /// skipped; ones whose file is gone are counted and said.
    pub(super) fn restore_window(&mut self, win: &WorkspaceWindow, ctx: &egui::Context) -> usize {
        self.home_open = false;
        let mut missing = 0;
        let wanted: Vec<&WorkspaceDoc> = win
            .docs
            .iter()
            .filter(|d| !self.all_tabs().any(|t| t.path.as_deref().map(|p| p.to_string_lossy() == d.path.as_str()).unwrap_or(false)))
            .filter(|d| {
                let ok = std::path::Path::new(&d.path).is_file();
                if !ok {
                    missing += 1;
                }
                ok
            })
            .collect();
        let blank = self.tabs.len() == 1 && self.tabs[0].path.is_none() && !self.tabs[0].editor.dirty && self.tabs[0].editor.doc.plain_text().is_empty();
        let panes = win.panes && self.settings.workspace;
        let opened;
        if wanted.is_empty() {
            opened = 0;
        } else if blank {
            opened = self.open_saved_docs(&wanted, panes);
            if opened > 0 && self.win_name.is_none() {
                self.win_name = win.name.clone();
            }
        } else {
            self.next_id += 1;
            let mut fresh = Win::new(self.next_id, Vec::new());
            self.swap_win(&mut fresh);
            let n = self.open_saved_docs(&wanted, panes);
            self.swap_win(&mut fresh);
            if n > 0 {
                fresh.name = win.name.clone();
                fresh.refocus_editor = true;
                self.others.push(fresh);
            }
            opened = n;
        }
        if missing > 0 {
            self.say(format!("{missing} {} couldn't be reopened because the file is gone.", if missing == 1 { "document" } else { "documents" }), ctx);
        }
        opened
    }

    /// Open documents into the drawn window and put them back in their panes.
    fn open_saved_docs(&mut self, docs: &[&WorkspaceDoc], panes: bool) -> usize {
        let mut n = 0;
        for d in docs {
            let before = self.tabs.len();
            self.open_path(std::path::Path::new(&d.path));
            if self.tabs.len() > before || self.tabs.iter().any(|t| t.path.as_deref().map(|p| p.to_string_lossy() == d.path.as_str()).unwrap_or(false)) {
                n += 1;
                if let (true, Some(slot)) = (panes, d.slot) {
                    if let Some(t) = self.tabs.iter().find(|t| t.path.as_deref().map(|p| p.to_string_lossy() == d.path.as_str()).unwrap_or(false)) {
                        self.slot_of.insert(t.uid, (slot as usize).min(2));
                    }
                }
            }
        }
        n
    }

    // ---------- the screen ----------

    /// The Home screen, in place of the document.
    pub(super) fn home_screen(&mut self, ctx: &egui::Context) {
        // The screen goes away when something opens or closes behind it.
        let tabs_now: Vec<u64> = self.tabs.iter().map(|t| t.uid).collect();
        if tabs_now != self.home_tabs {
            self.home_open = false;
            return;
        }
        let time = ctx.input(|i| i.time);
        if time - self.home_sessions_at > 2.0 {
            self.home_sessions_at = time;
            self.home_sessions = crate::sessions::list();
            self.home_sessions.sort_by(|a, b| b.saved_at.cmp(&a.saved_at));
        }
        let t_now = now();
        let enabled = !self.settings.no_last_workspace;
        let last = self.home_data.last_workspace(enabled).cloned();
        let layout = self.home_data.saved_layout(enabled).cloned();
        let recents = self.home_data.recents.clone();
        let workspaces = self.home_data.recent_workspaces.clone();
        let sessions = self.home_sessions.clone();
        let asking = self.forget_ask.clone();
        let total_cards = self.learn.store.total_count(&cardmirror_core::learn::Scope::All);
        let due_all = self.learn.store.due_count(&cardmirror_core::learn::Scope::All, &crate::learn::today());
        let breakdown = self.learn.store.review_breakdown(&crate::learn::today());
        // A snapshot new to the screen starts with every window ticked.
        for (snap, ticks) in [(&last, &mut self.home_last_ticks), (&layout, &mut self.home_layout_ticks)] {
            if let Some(s) = snap {
                if ticks.0 != Some(s.saved_at) {
                    *ticks = (Some(s.saved_at), (0..s.windows.len()).collect());
                }
            }
        }
        let (last_ticks, layout_ticks) = (self.home_last_ticks.1.clone(), self.home_layout_ticks.1.clone());
        let mut new_last = last_ticks.clone();
        let mut new_layout = layout_ticks.clone();
        let mut acts: Vec<Act> = Vec::new();
        let page = self.settings.display.palette().page;
        let can_return = self.home_can_return;
        let desktop_runners = 8usize;
        let _ = desktop_runners;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(page).inner_margin(egui::Margin::symmetric(24, 12))).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    ui.set_max_width(780.0);
                    ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                        ui.horizontal(|ui| {
                            if can_return && ui.button("Back to document").clicked() {
                                acts.push(Act::Back);
                            }
                            if ui.button("Settings").on_hover_text("Open settings").clicked() {
                                acts.push(Act::Settings);
                            }
                            self.updater.chip(ui);
                        });
                        ui.add_space(8.0);
                        ui.horizontal(|ui| {
                            ui.label(RichText::new("CardMirror").size(34.0).strong());
                            ui.label(RichText::new(format!("Native v{}", crate::app::APP_VERSION)).weak());
                        });
                        ui.label(RichText::new("Open a document to start, or pick up where you left off.").weak());
                        ui.add_space(10.0);

                        // The primary actions (1-3).
                        ui.horizontal_wrapped(|ui| {
                            if action_card(ui, 1, "New document", "Create a new document.", true) {
                                acts.push(Act::New);
                            }
                            if action_card(ui, 2, "Open…", "Browse for a .cmir or .docx file.", true) {
                                acts.push(Act::Open);
                            }
                            if action_card(ui, 3, "Compare documents", "See a line-by-line diff between two .cmir or .docx files.", true) {
                                acts.push(Act::Compare);
                            }
                        });

                        // Last workspace, and the layout saved on purpose.
                        if last.is_some() || layout.is_some() {
                            ui.add_space(10.0);
                            ui.horizontal(|ui| {
                                ui.heading("Last workspace");
                                if last.is_some() && ui.small_button("Forget").on_hover_text("Forget the saved workspace").clicked() {
                                    acts.push(Act::ForgetLast);
                                }
                            });
                            if let Some(s) = &last {
                                snapshot_block(ui, "last", s, &mut new_last, &mut acts);
                            }
                            if let Some(s) = &layout {
                                ui.horizontal(|ui| {
                                    ui.label(RichText::new("Saved layout").strong());
                                    if ui.small_button("Forget").on_hover_text("Forget the saved layout").clicked() {
                                        acts.push(Act::ForgetLayout);
                                    }
                                });
                                snapshot_block(ui, "layout", s, &mut new_layout, &mut acts);
                            }
                        }

                        // Recent files and workspaces, newest first.
                        ui.add_space(10.0);
                        ui.horizontal(|ui| {
                            ui.heading("Recent");
                            if ui.small_button("Clear").on_hover_text("Clear recent files and workspaces").clicked() {
                                acts.push(Act::ClearRecents);
                            }
                        });
                        if recents.is_empty() && workspaces.is_empty() {
                            ui.label(RichText::new("Nothing recent yet.").weak());
                        }
                        enum Row<'a> {
                            File(&'a hm::RecentFile),
                            Space(&'a hm::RecentWorkspace),
                        }
                        let mut rows: Vec<(u64, Row)> = recents.iter().map(|r| (r.last_opened_at, Row::File(r))).chain(workspaces.iter().map(|w| (w.closed_at, Row::Space(w)))).collect();
                        rows.sort_by(|a, b| b.0.cmp(&a.0));
                        for (_, row) in rows {
                            match row {
                                Row::File(r) => {
                                    ui.horizontal(|ui| {
                                        let fmt = r.format.clone().unwrap_or_else(|| "?".into()).to_uppercase();
                                        ui.label(RichText::new(fmt).small().monospace().weak());
                                        if ui.link(cardmirror_core::learn::strip_known_ext(&r.filename)).on_hover_text(&r.path).clicked() {
                                            acts.push(Act::OpenRecent(r.path.clone()));
                                        }
                                        ui.add(egui::Label::new(RichText::new(&r.path).small().weak()).truncate());
                                    });
                                }
                                Row::Space(w) => {
                                    ui.horizontal(|ui| {
                                        ui.label(RichText::new(format!("{} DOCS", w.docs.len())).small().monospace().weak());
                                        let names: Vec<String> = w.docs.iter().map(|d| cardmirror_core::learn::strip_known_ext(&d.filename)).collect();
                                        if ui.link(names.join("  +  ")).on_hover_text(names.join(" + ")).clicked() {
                                            acts.push(Act::OpenRecentWorkspace(w.docs.clone()));
                                        }
                                        ui.label(RichText::new(format!("closed {}", hm::relative_time(t_now, w.closed_at))).small().weak());
                                        if ui.small_button("✕").on_hover_text("Remove this workspace suggestion").clicked() {
                                            acts.push(Act::ForgetRecentWorkspace(w.id.clone()));
                                        }
                                    });
                                }
                            }
                        }

                        // Saved collaboration sessions.
                        if !sessions.is_empty() {
                            ui.add_space(10.0);
                            ui.heading("Sessions");
                            for rec in &sessions {
                                ui.horizontal(|ui| {
                                    let role = if rec.spectator { "WATCHING" } else if rec.host { "HOST" } else { "JOINED" };
                                    ui.label(RichText::new(role).small().monospace().weak());
                                    let title = if rec.title.is_empty() { "Collaboration session" } else { rec.title.as_str() };
                                    if ui.link(title).on_hover_text(if rec.spectator { "Watch this session again" } else { "Resume this collaboration session" }).clicked() {
                                        acts.push(Act::Resume(rec.clone()));
                                    }
                                    ui.label(RichText::new(format!("saved {}", hm::relative_time(t_now, rec.saved_at))).small().weak());
                                    if asking.as_deref() == Some(rec.room.as_str()) {
                                        if ui.small_button("End for everyone").clicked() {
                                            acts.push(Act::ForgetSession(rec.room.clone(), true));
                                        }
                                        if ui.small_button("Just forget my copy").clicked() {
                                            acts.push(Act::ForgetSession(rec.room.clone(), false));
                                        }
                                    } else if ui.small_button("✕").on_hover_text("Forget this session").clicked() {
                                        acts.push(if rec.host { Act::AskForgetSession(rec.room.clone()) } else { Act::ForgetSession(rec.room.clone(), false) });
                                    }
                                });
                            }
                        }

                        // Utilities (4 and up), in the desktop's order.
                        ui.add_space(10.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.vertical(|ui| {
                                ui.heading("Clean");
                                if action_card(ui, 4, "Clean styles", "Clean .docx files' styles to the Verbatim standard.", true) {
                                    acts.push(Act::Clean);
                                }
                            });
                            ui.vertical(|ui| {
                                ui.heading("Quick Cards");
                                if action_card(ui, 5, "Manage quick cards", "Browse, edit, import, and export your reusable snippets.", true) {
                                    acts.push(Act::QuickCards);
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.horizontal_wrapped(|ui| {
                            ui.vertical(|ui| {
                                ui.heading("Learn");
                                if total_cards == 0 {
                                    action_card(ui, 6, "Review all", "No flashcards yet — select text in a document and choose Create Flashcard.", false);
                                } else if action_card(ui, 6, if due_all > 0 { "Review all due" } else { "Review all" }, &if due_all > 0 { format!("{due_all} due · {total_cards} total") } else { format!("All caught up · {total_cards} total") }, true) {
                                    acts.push(Act::ReviewAll);
                                }
                                if action_card(ui, 7, "Manage flashcards", "Browse, edit, suspend, and delete your flashcards by file.", true) {
                                    acts.push(Act::ManageFlashcards);
                                }
                                ui.horizontal_wrapped(|ui| {
                                    for r in &breakdown {
                                        let name = cardmirror_core::learn::strip_known_ext(&r.label);
                                        if ui.button(format!("{}  {}", r.due, name)).on_hover_text(format!("Review {}", r.label)).clicked() {
                                            acts.push(Act::Review(r.scope.clone(), format!("Review — {name}")));
                                        }
                                    }
                                });
                            });
                            ui.vertical(|ui| {
                                ui.heading("Settings");
                                if action_card(ui, 8, "Settings", "Appearance, keyboard shortcuts, files, and everything else.", true) {
                                    acts.push(Act::Settings);
                                }
                            });
                        });
                    });
                });
            });
        });
        self.home_last_ticks.1 = new_last;
        self.home_layout_ticks.1 = new_layout;

        // Esc goes back to the document; 1-8 run the tiles (bare keys, and only
        // when nothing else has the keyboard).
        let typing = ctx.memory(|m| m.focused().is_some());
        let modal = self.show_settings
            || self.qc_manage
            || self.learn.manage_open
            || self.learn.has_session()
            || self.palette.open
            || self.compare.open
            || self.clean.open
            || self.collab_join.is_some()
            || self.confirm_close.is_some()
            || self.name_prompt.is_some()
            || self.updater.dialog_open
            || self.password_prompt.is_some()
            || self.save_as.is_some();
        if !typing && !modal {
            if can_return && ctx.input_mut(|i| i.consume_key(Modifiers::NONE, Key::Escape)) {
                acts.push(Act::Back);
            }
            let keys = [Key::Num1, Key::Num2, Key::Num3, Key::Num4, Key::Num5, Key::Num6, Key::Num7, Key::Num8];
            for (i, k) in keys.iter().enumerate() {
                if ctx.input_mut(|inp| inp.consume_key(Modifiers::NONE, *k)) {
                    acts.push(match i {
                        0 => Act::New,
                        1 => Act::Open,
                        2 => Act::Compare,
                        3 => Act::Clean,
                        4 => Act::QuickCards,
                        5 => {
                            if total_cards > 0 {
                                Act::ReviewAll
                            } else {
                                continue;
                            }
                        }
                        6 => Act::ManageFlashcards,
                        _ => Act::Settings,
                    });
                }
            }
        }
        for a in acts {
            self.home_act(a, ctx);
        }
    }

    fn home_act(&mut self, a: Act, ctx: &egui::Context) {
        match a {
            Act::Back => self.home_open = false,
            Act::New => {
                // Over only the blank starter, that is the new document.
                let blank = self.tabs.len() == 1 && self.tabs[0].path.is_none() && !self.tabs[0].editor.dirty && self.tabs[0].editor.doc.plain_text().is_empty();
                if blank && !self.home_can_return {
                    self.home_open = false;
                } else {
                    self.new_tab();
                }
            }
            Act::Open => self.open_dialog(),
            Act::Compare => self.compare.open = true,
            Act::Clean => self.clean.open = true,
            Act::QuickCards => self.qc_manage = true,
            Act::ReviewAll => self.learn.start_session(cardmirror_core::learn::Scope::All, "Review — all"),
            Act::Review(scope, title) => self.learn.start_session(scope, &title),
            Act::ManageFlashcards => self.learn.manage_open = true,
            Act::Settings => self.show_settings = true,
            Act::OpenRecent(p) => {
                let path = PathBuf::from(&p);
                self.open_path(&path);
                // A file that is gone is dropped from the list.
                if !path.exists() {
                    self.home_data.remove_recent(&p);
                }
            }
            Act::OpenRecentWorkspace(docs) => {
                let wins = WorkspaceWindow { name: None, panes: false, docs: docs.iter().map(|d| WorkspaceDoc { path: d.path.clone(), filename: d.filename.clone(), format: d.format.clone(), slot: None }).collect() };
                self.restore_window(&wins, ctx);
            }
            Act::ForgetRecentWorkspace(id) => self.home_data.remove_recent_workspace(&id),
            Act::ClearRecents => self.home_data.clear_recents(),
            Act::ReopenWindows(wins) => {
                for w in &wins {
                    self.restore_window(w, ctx);
                }
            }
            Act::ForgetLast => self.home_data.clear_last_workspace(),
            Act::ForgetLayout => self.home_data.clear_saved_layout(),
            Act::Resume(rec) => {
                self.home_open = false;
                self.rejoin_saved(&rec, ctx);
            }
            Act::AskForgetSession(room) => self.forget_ask = Some(room),
            Act::ForgetSession(room, end) => {
                if end {
                    if let Some(rec) = self.home_sessions.iter().find(|r| r.room == room).cloned() {
                        let _ = self.relay(rec.pass.as_deref()).delete_room(&room);
                    }
                }
                crate::sessions::delete(&room);
                self.forget_ask = None;
                self.home_sessions_at = -10.0;
            }
        }
    }
}

/// A tile: a title and a line, with the key that runs it.
fn action_card(ui: &mut egui::Ui, key: usize, title: &str, sub: &str, enabled: bool) -> bool {
    ui.vertical(|ui| {
        ui.set_max_width(240.0);
        let text = egui::RichText::new(format!("{title}   [{key}]")).strong();
        let r = ui.add_enabled(enabled, egui::Button::new(text).min_size(egui::vec2(240.0, 28.0)));
        ui.add(egui::Label::new(RichText::new(sub).small().weak()).wrap());
        r.clicked()
    })
    .inner
}

/// One saved snapshot: an Open button for the ticked windows, then a row per
/// window (a tick box, its name or document count, its documents).
fn snapshot_block(ui: &mut egui::Ui, id: &str, s: &Snapshot, ticked: &mut BTreeSet<usize>, acts: &mut Vec<Act>) {
    let n = ticked.len();
    let label = if n == 0 { "Open (no windows ticked)".to_string() } else { format!("Open {n} {}", if n == 1 { "window" } else { "windows" }) };
    if ui.add_enabled(n > 0, egui::Button::new(label)).clicked() {
        acts.push(Act::ReopenWindows(s.windows.iter().enumerate().filter(|(i, _)| ticked.contains(i)).map(|(_, w)| w.clone()).collect()));
    }
    for (i, w) in s.windows.iter().enumerate() {
        let count = format!("{} {}", w.docs.len(), if w.docs.len() == 1 { "doc" } else { "docs" });
        let mut on = ticked.contains(&i);
        ui.horizontal(|ui| {
            if ui.checkbox(&mut on, w.name.clone().unwrap_or_else(|| count.clone())).changed() {
                if on {
                    ticked.insert(i);
                } else {
                    ticked.remove(&i);
                }
            }
            if w.name.is_some() {
                ui.label(RichText::new(&count).small().weak());
            }
        });
        for d in &w.docs {
            ui.horizontal(|ui| {
                ui.add_space(24.0);
                ui.label(RichText::new(d.format.clone().unwrap_or_else(|| "?".into()).to_uppercase()).small().monospace().weak());
                ui.label(cardmirror_core::learn::strip_known_ext(&d.filename)).on_hover_text(&d.path);
                ui.add(egui::Label::new(RichText::new(&d.path).small().weak()).truncate());
            });
        }
    }
    let _ = id;
}
