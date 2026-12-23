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
    Convert,
    QuickCards,
    ReviewAll,
    ManageFlashcards,
    Settings,
    OpenRecent(String),
    OpenRecentWorkspace(Vec<RecentWorkspaceDoc>),
    ForgetRecentWorkspace(String),
    ClearRecents,
    ClearExports,
    NewFlow,
    OpenFlow,
    OpenFlowPath(String),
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

    /// A file saved in place moves to the top of Recent.
    pub(super) fn record_saved(&mut self, path: &std::path::Path, title: &str, format: Format, auto: bool) {
        if self.home_data.record_save(&path.to_string_lossy(), title, Some(format_word(format)), auto, now()) {
            self.settings.recent.retain(|p| p != path);
            self.settings.recent.insert(0, path.to_path_buf());
            self.settings.recent.truncate(12);
        }
    }

    /// A copy written from the document goes on the Recent exports list.
    pub(super) fn record_export(&mut self, path: &std::path::Path) {
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        self.home_data.record_export(&path.to_string_lossy(), &name, Some(format_word(Format::of(path))), now());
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
        let exports = self.home_data.recent_exports.clone();
        // Flows opened or saved here, then the ones in the search folders.
        let scope = self.settings.file_search.clone();
        self.file_index.ensure(&scope, time, false, ctx);
        let mut flows: Vec<(String, String, bool)> = self.flows.recents.iter().take(6).map(|r| (r.path.to_string_lossy().into_owned(), r.name.clone(), true)).collect();
        if let Ok(d) = self.file_index.data.lock() {
            for f in cardmirror_core::search::search_flows(&d.flows, "", 12) {
                let path = f.file.path.to_string_lossy().into_owned();
                if let Some(r) = flows.iter_mut().find(|r| r.0 == path) {
                    r.2 = f.cardmirror;
                } else if flows.len() < 12 {
                    flows.push((path, f.file.name.clone(), f.cardmirror));
                }
            }
        }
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
        let can_return = self.home_can_return;
        let desktop_runners = 8usize;
        let _ = desktop_runners;
        let tk = crate::chrome::tokens(ctx);
        // The Home screen follows the window's theme (the document page is always white).
        let page = tk.bg;
        egui::CentralPanel::default().frame(egui::Frame::new().fill(page).inner_margin(egui::Margin::symmetric(16, 0))).show(ctx, |ui| {
            egui::ScrollArea::vertical().auto_shrink([false, false]).show(ui, |ui| {
                ui.vertical_centered(|ui| {
                    // The desktop's column: three 216 px tiles with 12 px gaps.
                    let width = ui.available_width().min(672.0);
                    ui.set_max_width(width);
                    ui.with_layout(egui::Layout::top_down(egui::Align::LEFT), |ui| {
                        ui.add_space(72.0);
                        ui.horizontal(|ui| {
                            if can_return && crate::chrome::text_button(ui, "\u{2190} Back to document").on_hover_text("Esc").clicked() {
                                acts.push(Act::Back);
                            }
                            self.updater.chip(ui);
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                if crate::chrome::text_button(ui, "Settings").on_hover_text("Open settings").clicked() {
                                    acts.push(Act::Settings);
                                }
                            });
                        });
                        ui.add_space(14.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 10.0;
                            ui.label(crate::chrome::bold("CardMirror").size(32.0).color(tk.text));
                            ui.add_space(-2.0);
                            ui.label(RichText::new(format!("Native v{}", crate::app::APP_VERSION)).size(12.5).color(tk.text_secondary));
                        });
                        ui.label(RichText::new("Open a document to start, or pick up where you left off.").size(15.0).color(tk.text_secondary));
                        ui.add_space(28.0);

                        let gap = 12.0;
                        let tw = ((width - 2.0 * gap) / 3.0).floor();
                        let tile = egui::vec2(tw, 118.0);
                        // The primary actions (1-3).
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            if crate::chrome::tile(ui, 1, tile, "New document", "Create a new document.", true).on_hover_text("1").clicked() {
                                acts.push(Act::New);
                            }
                            if crate::chrome::tile(ui, 2, tile, "Open\u{2026}", "Browse for a .cmir or .docx file.", true).on_hover_text("2").clicked() {
                                acts.push(Act::Open);
                            }
                            if crate::chrome::tile(ui, 3, tile, "Compare documents", "See a line-by-line diff between two .cmir or .docx files.", true).on_hover_text("3").clicked() {
                                acts.push(Act::Compare);
                            }
                        });

                        // Last workspace, and the layout saved on purpose.
                        if last.is_some() || layout.is_some() {
                            ui.add_space(36.0);
                            section_head(ui, "Last workspace", last.is_some().then_some("Forget"), || acts.push(Act::ForgetLast));
                            if let Some(s) = &last {
                                snapshot_block(ui, "last", s, &mut new_last, &mut acts);
                            }
                            if let Some(s) = &layout {
                                ui.add_space(8.0);
                                section_head(ui, "Saved layout", Some("Forget"), || acts.push(Act::ForgetLayout));
                                snapshot_block(ui, "layout", s, &mut new_layout, &mut acts);
                            }
                        }

                        // Recent files and workspaces, newest first (the workspace
                        // section above ends with the desktop's 1.1rem margin).
                        ui.add_space(if last.is_some() || layout.is_some() { 18.0 } else { 36.0 });
                        section_head(ui, "Recent", Some("Clear"), || acts.push(Act::ClearRecents));
                        if recents.is_empty() && workspaces.is_empty() {
                            ui.label(RichText::new("Nothing recent yet.").size(13.5).color(tk.text_secondary));
                        }
                        enum Row<'a> {
                            File(&'a hm::RecentFile),
                            Space(&'a hm::RecentWorkspace),
                        }
                        let mut rows: Vec<(u64, Row)> = recents.iter().map(|r| (r.last_opened_at, Row::File(r))).chain(workspaces.iter().map(|w| (w.closed_at, Row::Space(w)))).collect();
                        rows.sort_by(|a, b| b.0.cmp(&a.0));
                        let spacing = ui.spacing().item_spacing.y;
                        ui.spacing_mut().item_spacing.y = 2.0;
                        for (_, row) in rows {
                            match row {
                                Row::File(r) => {
                                    let fmt = r.format.clone().unwrap_or_else(|| "?".into()).to_uppercase();
                                    let name = cardmirror_core::learn::strip_known_ext(&r.filename);
                                    if recent_row(ui, &fmt, &name, &r.path, None).on_hover_text(&r.path).clicked() {
                                        acts.push(Act::OpenRecent(r.path.clone()));
                                    }
                                }
                                Row::Space(w) => {
                                    let names: Vec<String> = w.docs.iter().map(|d| cardmirror_core::learn::strip_known_ext(&d.filename)).collect();
                                    let when = format!("closed {}", hm::relative_time(t_now, w.closed_at));
                                    let mut forget = false;
                                    if recent_row(ui, &format!("{} DOCS", w.docs.len()), &names.join("  +  "), &when, Some(&mut forget)).on_hover_text(names.join(" + ")).clicked() {
                                        acts.push(Act::OpenRecentWorkspace(w.docs.clone()));
                                    }
                                    if forget {
                                        acts.push(Act::ForgetRecentWorkspace(w.id.clone()));
                                    }
                                }
                            }
                        }

                        // Flows, between Recent and Sessions.
                        ui.spacing_mut().item_spacing.y = spacing;
                        ui.add_space(18.0);
                        ui.horizontal(|ui| {
                            crate::chrome::section_label(ui, "Flows");
                            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                                ui.spacing_mut().item_spacing.x = 12.0;
                                if crate::chrome::text_button(ui, "Open flow\u{2026}").on_hover_text("Open a flow saved as .xlsx").clicked() {
                                    acts.push(Act::OpenFlow);
                                }
                                if crate::chrome::text_button(ui, "New flow").on_hover_text("Start a new flow along the bottom of the window").clicked() {
                                    acts.push(Act::NewFlow);
                                }
                            });
                        });
                        ui.add_space(6.0);
                        ui.spacing_mut().item_spacing.y = 2.0;
                        if flows.is_empty() {
                            ui.label(RichText::new("No flows yet. Flows saved in your search folders show up here.").size(13.5).color(tk.text_secondary));
                        }
                        for (path, name, own) in &flows {
                            let name = name.strip_suffix(".xlsx").unwrap_or(name);
                            if recent_row(ui, if *own { "FLOW" } else { "XLSX" }, name, path, None).on_hover_text(path).clicked() {
                                acts.push(Act::OpenFlowPath(path.clone()));
                            }
                        }
                        ui.spacing_mut().item_spacing.y = spacing;
                        // Saved collaboration sessions.
                        if !sessions.is_empty() {
                            ui.add_space(28.0);
                            section_head(ui, "Sessions", None, || {});
                            for rec in &sessions {
                                ui.horizontal(|ui| {
                                    let role = if rec.spectator { "WATCHING" } else if rec.host { "HOST" } else { "JOINED" };
                                    ui.label(RichText::new(role).size(10.5).monospace().color(tk.text_faint));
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
                                    } else if crate::chrome::text_button(ui, "\u{d7}").on_hover_text("Forget this session").clicked() {
                                        acts.push(if rec.host { Act::AskForgetSession(rec.room.clone()) } else { Act::ForgetSession(rec.room.clone(), false) });
                                    }
                                });
                            }
                        }

                        // Copies written from a document, apart from the files worked on.
                        if !exports.is_empty() {
                            ui.add_space(18.0);
                            section_head(ui, "Recent exports", Some("Clear"), || acts.push(Act::ClearExports));
                            ui.spacing_mut().item_spacing.y = 2.0;
                            for r in &exports {
                                let fmt = r.format.clone().unwrap_or_else(|| "?".into()).to_uppercase();
                                if recent_row(ui, &fmt, &cardmirror_core::learn::strip_known_ext(&r.filename), &r.path, None).on_hover_text(&r.path).clicked() {
                                    acts.push(Act::OpenRecent(r.path.clone()));
                                }
                            }
                            ui.spacing_mut().item_spacing.y = spacing;
                        }

                        // Utilities (4 and up), in the desktop's order: each a
                        // labelled column of the same three-wide grid.
                        ui.add_space(36.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            ui.vertical(|ui| {
                                ui.set_width(tw);
                                crate::chrome::section_label(ui, "Clean");
                                ui.add_space(6.0);
                                if crate::chrome::tile(ui, 4, tile, "Clean styles", "Clean a .docx file\u{2019}s styles to the Verbatim standard.", true).on_hover_text("4").clicked() {
                                    acts.push(Act::Clean);
                                }
                            });
                            ui.vertical(|ui| {
                                ui.set_width(tw);
                                crate::chrome::section_label(ui, "Convert");
                                ui.add_space(6.0);
                                if crate::chrome::tile(ui, 9, tile, "Bulk convert", "Batch-convert files between .docx and .cmir.", true).clicked() {
                                    acts.push(Act::Convert);
                                }
                            });
                            ui.vertical(|ui| {
                                ui.set_width(tw);
                                crate::chrome::section_label(ui, "Quick Cards");
                                ui.add_space(6.0);
                                if crate::chrome::tile(ui, 5, tile, "Manage quick cards", "Browse, edit, import, and export your reusable snippets.", true).on_hover_text("5").clicked() {
                                    acts.push(Act::QuickCards);
                                }
                            });
                        });
                        ui.add_space(20.0);
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = gap;
                            ui.vertical(|ui| {
                                ui.set_width(2.0 * tw + gap);
                                crate::chrome::section_label(ui, "Learn");
                                ui.add_space(6.0);
                                ui.horizontal(|ui| {
                                    ui.spacing_mut().item_spacing.x = gap;
                                    if total_cards == 0 {
                                        crate::chrome::tile(ui, 6, tile, "Review all", "No flashcards yet \u{2014} select text in a document and choose Create Flashcard.", false);
                                    } else {
                                        let (title, sub) = if due_all > 0 { ("Review all due", format!("{due_all} due \u{b7} {total_cards} total")) } else { ("Review all", format!("All caught up \u{b7} {total_cards} total")) };
                                        if crate::chrome::tile(ui, 6, tile, title, &sub, true).on_hover_text("6").clicked() {
                                            acts.push(Act::ReviewAll);
                                        }
                                    }
                                    let sub = if total_cards == 0 { "Import flashcards from a file, or browse once you have some." } else { "Browse, edit, suspend, and delete your flashcards by file." };
                                    if crate::chrome::tile(ui, 7, tile, "Manage flashcards", sub, true).on_hover_text("7").clicked() {
                                        acts.push(Act::ManageFlashcards);
                                    }
                                });
                                if !breakdown.is_empty() {
                                    ui.add_space(6.0);
                                    ui.horizontal_wrapped(|ui| {
                                        for r in &breakdown {
                                            let name = cardmirror_core::learn::strip_known_ext(&r.label);
                                            if ui.button(format!("{}  {}", r.due, name)).on_hover_text(format!("Review {}", r.label)).clicked() {
                                                acts.push(Act::Review(r.scope.clone(), format!("Review \u{2014} {name}")));
                                            }
                                        }
                                    });
                                }
                            });
                            ui.vertical(|ui| {
                                ui.set_width(tw);
                                crate::chrome::section_label(ui, "Settings");
                                ui.add_space(6.0);
                                if crate::chrome::tile(ui, 8, tile, "Settings", "Appearance, keyboard shortcuts, files, and everything else.", true).on_hover_text("8").clicked() {
                                    acts.push(Act::Settings);
                                }
                            });
                        });
                        ui.add_space(48.0);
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

    /// A recent file isn't where it was (`openRecentInPlace`): find it, or
    /// forget it.
    pub(super) fn lost_recent_ui(&mut self, ctx: &egui::Context) {
        let Some(p) = self.lost_recent.clone() else { return };
        let path = PathBuf::from(&p);
        let name = path.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
        let cards = [("Locate\u{2026}", "Browse for where this file lives now."), ("Remove from Recents", "Just forget this entry \u{2014} the file itself isn\u{2019}t touched.")];
        let detail = "Its saved location can\u{2019}t be found \u{2014} it may have been moved, renamed, or deleted.";
        let Some(pick) = crate::chrome::ask(ctx, "lost-recent", &format!("\"{name}\" couldn\u{2019}t be found"), detail, &cards, "Cancel") else { return };
        self.lost_recent = None;
        match pick {
            Some(0) => {
                let mut d = rfd::FileDialog::new().add_filter("Documents", &["docx", "cmir"]);
                if let Some(dir) = crate::disk::nearest_existing_dir(&path) {
                    d = d.set_directory(dir);
                }
                if let Some(f) = d.pick_file() {
                    self.home_data.remove_recent(&p);
                    self.open_picked(&f);
                }
            }
            Some(_) => self.home_data.remove_recent(&p),
            None => {}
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
            Act::Open => self.open_dialog(None),
            Act::Compare => self.compare.open = true,
            Act::Clean => self.clean.open = true,
            Act::Convert => {
                // .docx becomes .cmir and .cmir becomes .docx, saved beside the original.
                let Some(files) = rfd::FileDialog::new().set_title("Choose files to convert").add_filter("Word or CardMirror", &["docx", "cmir"]).pick_files() else { return };
                let (mut done, mut failed) = (0, Vec::new());
                for p in files {
                    let from = if p.extension().is_some_and(|e| e.eq_ignore_ascii_case("cmir")) { Format::Cmir } else { Format::Docx };
                    let name = p.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
                    match Self::read_doc_file(&p, from) {
                        Ok((doc, _)) => {
                            let (ext, bytes) = match from {
                                Format::Docx => ("cmir", cardmirror_core::serialize_native(&doc, env!("CARGO_PKG_VERSION"))),
                                Format::Cmir => ("docx", cardmirror_core::export_docx(&doc, &cardmirror_core::ExportOptions { default_font: self.settings.export_font.clone() })),
                            };
                            let mut out = p.with_extension(ext);
                            let mut n = 1;
                            while out.exists() {
                                let stem = p.file_stem().map(|s| s.to_string_lossy().into_owned()).unwrap_or_default();
                                out = p.with_file_name(format!("{stem} (converted{}).{ext}", if n > 1 { format!(" {n}") } else { String::new() }));
                                n += 1;
                            }
                            match std::fs::write(&out, bytes) {
                                Ok(()) => done += 1,
                                Err(e) => failed.push(format!("{name}: {e}")),
                            }
                        }
                        Err(e) => failed.push(format!("{name}: {e}")),
                    }
                }
                let msg = if failed.is_empty() { format!("Converted {done} file{}, saved beside the originals.", if done == 1 { "" } else { "s" }) } else { format!("Converted {done}; couldn't convert {}", failed.join("; ")) };
                self.say(msg, ctx);
            }
            Act::QuickCards => self.qc_manage = true,
            Act::ReviewAll => self.learn.start_session(cardmirror_core::learn::Scope::All, "Review — all"),
            Act::Review(scope, title) => self.learn.start_session(scope, &title),
            Act::ManageFlashcards => self.learn.manage_open = true,
            Act::Settings => self.show_settings = true,
            Act::OpenRecent(p) => {
                let path = PathBuf::from(&p);
                if path.exists() {
                    self.open_picked(&path);
                } else {
                    self.lost_recent = Some(p);
                }
            }
            Act::OpenRecentWorkspace(docs) => {
                let wins = WorkspaceWindow { name: None, panes: false, docs: docs.iter().map(|d| WorkspaceDoc { path: d.path.clone(), filename: d.filename.clone(), format: d.format.clone(), slot: None }).collect() };
                self.restore_window(&wins, ctx);
            }
            Act::ForgetRecentWorkspace(id) => self.home_data.remove_recent_workspace(&id),
            Act::ClearRecents => self.home_data.clear_recents(),
            Act::ClearExports => self.home_data.recent_exports.clear(),
            Act::NewFlow => {
                self.home_open = false;
                self.new_flow();
            }
            Act::OpenFlow => self.open_flow(),
            Act::OpenFlowPath(p) => {
                self.home_open = false;
                self.open_flow_path(std::path::Path::new(&p));
            }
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

/// A section's uppercase label, with an optional text action on the right.
fn section_head(ui: &mut egui::Ui, label: &str, action: Option<&str>, mut on: impl FnMut()) {
    ui.horizontal(|ui| {
        crate::chrome::section_label(ui, label);
        if let Some(a) = action {
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if crate::chrome::text_button(ui, a).clicked() {
                    on();
                }
            });
        }
    });
    ui.add_space(6.0);
}

/// A format / count chip (`.pmd-home-recent-format`): CMIR in the heading
/// colours, DOCX in the cite colours, anything else (2 DOCS) muted.
fn badge(ui: &egui::Ui, painter: &egui::Painter, x: f32, cy: f32, text: &str) -> f32 {
    let t = crate::chrome::tokens_ui(ui);
    let dark = ui.visuals().dark_mode;
    let (bg, fg) = match text {
        "CMIR" => if dark { (egui::Color32::from_rgba_unmultiplied(107, 143, 238, 56), egui::Color32::from_rgb(0xa3, 0xc0, 0xff)) } else { (egui::Color32::from_rgba_unmultiplied(40, 103, 216, 31), egui::Color32::from_rgb(0x1d, 0x4e, 0xd8)) },
        "DOCX" => if dark { (egui::Color32::from_rgba_unmultiplied(160, 110, 60, 56), egui::Color32::from_rgb(0xd9, 0xb3, 0x89)) } else { (egui::Color32::from_rgba_unmultiplied(120, 80, 40, 38), egui::Color32::from_rgb(0x6e, 0x4a, 0x18)) },
        _ => (t.bg_soft, t.text_muted),
    };
    let spaced: String = text.chars().flat_map(|c| [c, '\u{200A}']).collect();
    let g = painter.layout_no_wrap(spaced.trim_end().to_string(), egui::FontId::new(10.24, crate::chrome::bold_family()), fg);
    let w = (g.size().x + 11.0).max(36.0);
    let r = egui::Rect::from_min_size(egui::pos2(x, cy - 9.0), egui::vec2(w, 18.0));
    painter.rect_filled(r, 6.0, bg);
    painter.galley(r.center() - g.size() / 2.0, g, fg);
    w
}

/// One recent entry (`.pmd-home-recent`): a chip, the name, and the muted
/// path or time at the right, the whole row clickable. `forget` (a closed
/// workspace) gives the row its border and a remove button beside it.
fn recent_row(ui: &mut egui::Ui, badge_text: &str, name: &str, detail: &str, forget: Option<&mut bool>) -> egui::Response {
    recent_row_h(ui, badge_text, name, detail, forget, 37.0)
}

fn recent_row_h(ui: &mut egui::Ui, badge_text: &str, name: &str, detail: &str, forget: Option<&mut bool>, height: f32) -> egui::Response {
    let t = crate::chrome::tokens_ui(ui);
    let w = ui.available_width();
    let boxed = forget.is_some();
    let row_w = if boxed { w - 34.0 } else { w };
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(row_w, height), egui::Sense::click());
    let resp = resp.on_hover_cursor(egui::CursorIcon::PointingHand);
    if resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, t.hover);
    }
    if boxed {
        ui.painter().rect_stroke(rect, 6.0, egui::Stroke::new(1.0_f32, t.border), egui::StrokeKind::Inside);
    }
    let p = ui.painter().with_clip_rect(rect);
    let cy = rect.center().y;
    let mut x = rect.min.x + 9.6;
    x += badge(ui, &p, x, cy, badge_text) + 9.6;
    let ng = p.layout_no_wrap(name.to_string(), egui::FontId::new(16.0, egui::FontFamily::Proportional), t.text);
    let max_name = (row_w * 0.4).max(80.0);
    let nw = ng.size().x.min(max_name);
    p.with_clip_rect(egui::Rect::from_min_max(egui::pos2(x, rect.min.y), egui::pos2(x + max_name, rect.max.y))).galley(egui::pos2(x, cy - ng.size().y / 2.0), ng, t.text);
    x += nw + 12.0;
    let right = rect.max.x - 9.6;
    if x < right {
        // Right-aligned; a long path keeps its tail (the desktop truncates on the left).
        let dg = p.layout_no_wrap(detail.to_string(), egui::FontId::proportional(12.5), t.text_muted);
        let dx = (right - dg.size().x).max(x);
        let clip = egui::Rect::from_min_max(egui::pos2(x, rect.min.y), egui::pos2(right, rect.max.y));
        let start = if dg.size().x > right - x { right - dg.size().x } else { dx };
        p.with_clip_rect(clip).galley(egui::pos2(start, cy - dg.size().y / 2.0), dg, t.text_muted);
    }
    if let Some(f) = forget {
        let xr = egui::Rect::from_center_size(egui::pos2(rect.max.x + 19.0, cy), egui::vec2(28.0, 28.0));
        let xresp = ui.interact(xr, resp.id.with("forget"), egui::Sense::click()).on_hover_text("Remove this workspace suggestion");
        if xresp.hovered() {
            ui.painter().rect_filled(xr, 6.0, t.hover);
        }
        crate::chrome::paint_icon(ui, xr.center(), 14.0, "close", if xresp.hovered() { t.text } else { t.text_muted });
        if xresp.clicked() {
            *f = true;
            return resp.with_new_rect(rect);
        }
    }
    resp
}

/// A full-width bordered row button (`.pmd-home-workspace-open`).
fn ws_button(ui: &mut egui::Ui, enabled: bool, add: impl FnOnce(&egui::Ui, &egui::Painter, egui::Rect)) -> egui::Response {
    let t = crate::chrome::tokens_ui(ui);
    let w = ui.available_width();
    let (rect, resp) = ui.allocate_exact_size(egui::vec2(w, 36.0), if enabled { egui::Sense::click() } else { egui::Sense::hover() });
    if enabled && resp.hovered() {
        ui.painter().rect_filled(rect, 6.0, t.hover);
    }
    ui.painter().rect_stroke(rect, 6.0, egui::Stroke::new(1.0_f32, t.border), egui::StrokeKind::Inside);
    let p = ui.painter().with_clip_rect(rect);
    add(ui, &p, rect);
    resp
}

/// One saved snapshot: an Open button for the ticked windows, then a row per
/// window (a tick box, its name or document count) with its documents under it.
fn snapshot_block(ui: &mut egui::Ui, id: &str, s: &Snapshot, ticked: &mut BTreeSet<usize>, acts: &mut Vec<Act>) {
    let t = crate::chrome::tokens_ui(ui);
    let n = ticked.len();
    let label = if n == 0 { "Open (no windows ticked)".to_string() } else { format!("Open {n} {}", if n == 1 { "window" } else { "windows" }) };
    let open = ws_button(ui, n > 0, |ui, p, r| {
        let col = if n > 0 { t.text } else { t.text_muted };
        let _ = ui;
        p.text(egui::pos2(r.min.x + 9.6, r.center().y), egui::Align2::LEFT_CENTER, &label, egui::FontId::proportional(15.5), col);
    });
    ui.add_space(5.6);
    if open.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
        acts.push(Act::ReopenWindows(s.windows.iter().enumerate().filter(|(i, _)| ticked.contains(i)).map(|(_, w)| w.clone()).collect()));
    }
    for (i, w) in s.windows.iter().enumerate() {
        let count = format!("{} {}", w.docs.len(), if w.docs.len() == 1 { "doc" } else { "docs" });
        let on = ticked.contains(&i);
        let title = w.name.clone().unwrap_or_else(|| count.clone());
        let r = ws_button(ui, true, |ui, p, r| {
            // The tick box, as the desktop's checkbox.
            let b = egui::Rect::from_center_size(egui::pos2(r.min.x + 9.6 + 8.0, r.center().y), egui::vec2(15.0, 15.0));
            if on {
                p.rect_filled(b, 3.0, t.accent);
                let q = |x: f32, y: f32| egui::pos2(b.min.x + x * b.width(), b.min.y + y * b.height());
                p.line(vec![q(0.24, 0.52), q(0.42, 0.70), q(0.77, 0.32)], egui::Stroke::new(2.0_f32, egui::Color32::WHITE));
            } else {
                p.rect_stroke(b, 3.0, egui::Stroke::new(1.0_f32, t.border), egui::StrokeKind::Inside);
            }
            let _ = ui;
            let g = p.layout_no_wrap(title.clone(), egui::FontId::proportional(15.5), t.text);
            let gx = b.max.x + 9.6;
            let gw = g.size().x;
            p.galley(egui::pos2(gx, r.center().y - g.size().y / 2.0), g, t.text);
            if w.name.is_some() {
                p.text(egui::pos2(gx + gw + 10.0, r.center().y), egui::Align2::LEFT_CENTER, &count, egui::FontId::proportional(12.5), t.text_muted);
            }
        });
        ui.add_space(-2.0);
        if r.on_hover_cursor(egui::CursorIcon::PointingHand).clicked() {
            if on {
                ticked.remove(&i);
            } else {
                ticked.insert(i);
            }
        }
        for d in &w.docs {
            ui.horizontal(|ui| {
                ui.add_space(22.4);
                let fmt = d.format.clone().unwrap_or_else(|| "?".into()).to_uppercase();
                let name = cardmirror_core::learn::strip_known_ext(&d.filename);
                let resp = recent_row_h(ui, &fmt, &name, &d.path, None, 30.0);
                resp.on_hover_text(&d.path);
            });
        }
    }
    let _ = id;
}
