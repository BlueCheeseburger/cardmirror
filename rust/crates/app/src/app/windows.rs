//! Several windows in one process (the desktop's `BrowserWindow`s).
//!
//! `App` keeps the window being drawn in its own fields (`tabs`, `active`,
//! the workspace slots, the find bar, …), so the rest of the app reads like
//! a single-window app. The other windows wait in `App::others` as [`Win`]s
//! and are swapped in around their own viewport's draw.

use super::{App, CloseRequest, Tab};
use crate::placement::{self, Outcome, Rect, Request};
use eframe::egui;

/// One window's own state: its documents, workspace layout and the bits of
/// UI that belong to a window rather than the app.
pub(super) struct Win {
    pub(super) id: u64,
    /// The name set with Name Window (`host:window-name-set`), if any.
    pub(super) name: Option<String>,
    pub(super) tabs: Vec<Tab>,
    pub(super) active: usize,
    pub(super) slot_of: std::collections::HashMap<u64, usize>,
    pub(super) slot_active: [Option<u64>; 3],
    pub(super) focused_slot: usize,
    pub(super) slot_hidden: [bool; 3],
    pub(super) slot_expanded: Option<usize>,
    pub(super) arranged: Option<ArrangedSplit>,
    pub(super) auto_scroll_tab: Option<usize>,
    pub(super) find_open: bool,
    pub(super) find_text: String,
    pub(super) replace_text: String,
    pub(super) focus_find: bool,
    pub(super) link_dialog: Option<(usize, crate::editor::LinkRequest, String, String)>,
    pub(super) refocus_editor: bool,
    pub(super) confirm_close: Option<CloseRequest>,
    pub(super) allow_close: bool,
    /// The Ctrl-Tab doc switcher over the focused pane, while Ctrl is held.
    pub(super) doc_switcher: Option<DocSwitcher>,
    /// This window shows the Home screen (see `home.rs`).
    pub(super) home_open: bool,
    pub(super) home_can_return: bool,
    pub(super) home_tabs: Vec<u64>,
}

/// The Ctrl-Tab doc switcher (`DocSwitcherOverlay`): the focused pane's
/// documents as they were when it opened, one highlighted.
pub(super) struct DocSwitcher {
    pub(super) order: Vec<u64>,
    pub(super) idx: usize,
}

impl DocSwitcher {
    /// Open on `order` from the visible document, one step in `dir`.
    pub(super) fn open(order: Vec<u64>, visible: Option<u64>, dir: i32) -> Self {
        let start = visible.and_then(|v| order.iter().position(|u| *u == v)).unwrap_or(0);
        let mut s = DocSwitcher { order, idx: start };
        s.step(dir);
        s
    }

    pub(super) fn step(&mut self, dir: i32) {
        let n = self.order.len() as i32;
        if n > 0 {
            self.idx = (self.idx as i32 + dir).rem_euclid(n) as usize;
        }
    }

    pub(super) fn target(&self) -> Option<u64> {
        self.order.get(self.idx).copied()
    }
}

/// What the app knows of a window beyond its documents: whether it is
/// minimized, and when it last had focus (for the window list's order).
#[derive(Default, Clone, Copy)]
pub(super) struct WinInfo {
    pub(super) minimized: bool,
    pub(super) maximized: bool,
    pub(super) fullscreen: bool,
    pub(super) last_focus: f64,
    /// The OS window's outer rectangle while it is in its normal state (the
    /// desktop's `getNormalBounds`), in points.
    pub(super) normal: Option<Rect>,
    /// Window frame size (outer minus inner), to turn a rectangle of the
    /// whole window into the inner size egui asks for.
    pub(super) decor: egui::Vec2,
    /// The size of the monitor the window is on.
    pub(super) monitor: Option<egui::Vec2>,
    /// Where the window was before Move / Snap took it out of a free
    /// position, for Restore (`freeBoundsByWindow`).
    pub(super) free: Option<Rect>,
}

/// A rectangle to put a window in once it has left maximized / full-screen /
/// minimized (window managers ignore a resize until it has).
pub(super) struct PendingBounds {
    pub(super) win: u64,
    pub(super) to: Rect,
    pub(super) deadline: f64,
}

/// The Name Window prompt: (window, text, focus the box).
pub(super) struct NamePrompt {
    pub(super) win: u64,
    pub(super) text: String,
    pub(super) focus: bool,
}

/// A window's OS title: its name if it has one, else the active document's.
pub(super) fn window_title(name: Option<&str>, active_label: &str) -> String {
    match name.map(str::trim).filter(|n| !n.is_empty()) {
        Some(n) => n.to_string(),
        None => format!("{active_label} — CardMirror"),
    }
}

impl Win {
    /// Bring a document to the top of its pane.
    pub(super) fn show_uid(&mut self, uid: u64) {
        if let Some(i) = self.tabs.iter().position(|t| t.uid == uid) {
            self.active = i;
            let s = self.slot_of.get(&uid).copied().unwrap_or(self.focused_slot);
            self.focused_slot = s;
            self.slot_active[s] = Some(uid);
            self.refocus_editor = true;
        }
    }

    pub(super) fn new(id: u64, tabs: Vec<Tab>) -> Self {
        Win {
            id,
            name: None,
            tabs,
            active: 0,
            slot_of: Default::default(),
            slot_active: [None; 3],
            focused_slot: 0,
            slot_hidden: [false; 3],
            slot_expanded: None,
            arranged: None,
            auto_scroll_tab: None,
            find_open: false,
            find_text: String::new(),
            replace_text: String::new(),
            focus_find: false,
            link_dialog: None,
            refocus_editor: true,
            confirm_close: None,
            allow_close: false,
            doc_switcher: None,
            home_open: false,
            home_can_return: false,
            home_tabs: Vec::new(),
        }
    }
}

impl App {
    /// Trade the drawn window's state with `w`'s (call twice to undo).
    pub(super) fn swap_win(&mut self, w: &mut Win) {
        use std::mem::swap;
        swap(&mut self.win_id, &mut w.id);
        swap(&mut self.win_name, &mut w.name);
        swap(&mut self.tabs, &mut w.tabs);
        swap(&mut self.active, &mut w.active);
        swap(&mut self.slot_of, &mut w.slot_of);
        swap(&mut self.slot_active, &mut w.slot_active);
        swap(&mut self.focused_slot, &mut w.focused_slot);
        swap(&mut self.slot_hidden, &mut w.slot_hidden);
        swap(&mut self.slot_expanded, &mut w.slot_expanded);
        swap(&mut self.arranged, &mut w.arranged);
        swap(&mut self.auto_scroll_tab, &mut w.auto_scroll_tab);
        swap(&mut self.find_open, &mut w.find_open);
        swap(&mut self.find_text, &mut w.find_text);
        swap(&mut self.replace_text, &mut w.replace_text);
        swap(&mut self.focus_find, &mut w.focus_find);
        swap(&mut self.link_dialog, &mut w.link_dialog);
        swap(&mut self.refocus_editor, &mut w.refocus_editor);
        swap(&mut self.confirm_close, &mut w.confirm_close);
        swap(&mut self.allow_close, &mut w.allow_close);
        swap(&mut self.doc_switcher, &mut w.doc_switcher);
        swap(&mut self.home_open, &mut w.home_open);
        swap(&mut self.home_can_return, &mut w.home_can_return);
        swap(&mut self.home_tabs, &mut w.home_tabs);
    }

    /// Every open tab in every window (the drawn window's first).
    pub(super) fn all_tabs(&self) -> impl Iterator<Item = &Tab> {
        self.tabs.iter().chain(self.others.iter().flat_map(|w| w.tabs.iter()))
    }

    /// The tab with this uid, in whichever window holds it.
    pub(super) fn tab_by_uid_mut(&mut self, uid: u64) -> Option<&mut Tab> {
        if let Some(t) = self.tabs.iter_mut().find(|t| t.uid == uid) {
            return Some(t);
        }
        self.others.iter_mut().flat_map(|w| w.tabs.iter_mut()).find(|t| t.uid == uid)
    }

    /// Once a frame, whichever windows are drawn: the timer's beeps, finished
    /// background saves, the recovery-copy tick.
    pub(super) fn global_tick(&mut self, ctx: &egui::Context) {
        // The theme follows its setting, and in System mode the OS, live.
        let dark = super::theme_is_dark(&self.settings.display.theme, ctx);
        if dark != self.settings.display.dark {
            self.settings.display.dark = dark;
            super::apply_theme(ctx, dark);
        }
        let now = crate::reading::now_ms();
        self.settings.reading.timer.check_expired(now);
        if self.settings.reading.timer.running {
            let rs = &self.settings.reading;
            // Beeps don't wait for the timer panel to be drawn.
            if let Some(kind) = self.beeper.tick(&rs.timer, now, &rs.flash_secs) {
                if rs.sound {
                    crate::beep::play(kind, rs.sound_volume);
                }
            }
            let every = if rs.sound { 100 } else { 250 };
            ctx.request_repaint_after(std::time::Duration::from_millis(every));
        } else {
            self.beeper = Default::default();
        }
        self.job_results(ctx);
        self.external_tick(ctx);
        self.link_sync();
        self.flow_tick(ctx);
        self.home_tick(ctx);
        self.updater.tick(ctx, !self.settings.no_auto_update_check, self.settings.update_checks_paused_until);
        let installed = self.plugin_list.clone();
        self.plugin_installer.tick(ctx, !self.settings.no_auto_update_check, self.settings.update_checks_paused_until, &installed);
        let t = ctx.input(|i| i.time);
        self.recovery_due = t - self.last_recovery_tick > 20.0;
        if self.recovery_due {
            self.last_recovery_tick = t;
            // Cards changed while the Electron app was open go into the shared
            // libraries once it has closed.
            self.learn.reload();
            self.qc.refresh();
        }
    }

    /// Draw the window whose state is in `App`'s fields, in `ctx`'s viewport.
    pub(super) fn window_pass(&mut self, ctx: &egui::Context, dialogs: u64) {
        if self.tabs.is_empty() {
            self.new_tab();
        }
        let (focused, minimized, now, maximized, fullscreen, outer, inner, monitor) = ctx.input(|i| {
            let v = i.viewport();
            (v.focused == Some(true), v.minimized == Some(true), i.time, v.maximized == Some(true), v.fullscreen == Some(true), v.outer_rect, v.inner_rect, v.monitor_size)
        });
        let info = self.win_info.entry(self.win_id).or_default();
        info.minimized = minimized;
        info.maximized = maximized;
        info.fullscreen = fullscreen;
        info.monitor = monitor;
        if let (Some(o), Some(i)) = (outer, inner) {
            info.decor = o.size() - i.size();
        }
        if !maximized && !fullscreen && !minimized {
            if let Some(o) = outer {
                info.normal = Some(Rect::new(o.min.x, o.min.y, o.width(), o.height()));
            }
        }
        if focused {
            info.last_focus = now;
            self.dialog_win = self.win_id;
        }
        self.apply_pending_bounds(ctx, now);
        if std::mem::take(&mut self.refocus_editor) {
            let e = &mut self.tabs[self.active].editor;
            if e.cell_at_caret().is_some() {
                e.request_focus = true;
            } else {
                ctx.memory_mut(|m| m.request_focus(e.id));
            }
        }
        self.frame_inner(ctx, self.win_id == dialogs);
        // A move asked for in this frame happens after it, so a window never
        // draws with its last document already gone.
        if let Some((uid, to)) = self.pending_move.take() {
            if let Some(i) = self.tabs.iter().position(|t| t.uid == uid) {
                self.move_tab_to_window(i, to, ctx);
            }
        }
    }

    /// Draw every other window in its own OS window.
    pub(super) fn other_windows(&mut self, ctx: &egui::Context, dialogs: u64) {
        let ids: Vec<u64> = self.others.iter().map(|w| w.id).collect();
        for id in ids {
            let Some(i) = self.others.iter().position(|w| w.id == id) else { continue };
            // Swap it in; the main window's state waits in its place, so
            // "the other windows" still covers every window but this one.
            let mut w = self.others.remove(i);
            self.swap_win(&mut w);
            let main = w.id;
            self.others.insert(i, w);
            let vb = egui::ViewportBuilder::default().with_title("CardMirror").with_inner_size([1200.0, 850.0]).with_min_inner_size([480.0, 320.0]);
            ctx.show_viewport_immediate(viewport_id(id), vb, |vctx, _class| self.window_pass(vctx, dialogs));
            let close = std::mem::take(&mut self.close_win);
            let j = self.others.iter().position(|w| w.id == main).expect("the main window's state is kept");
            let mut w = self.others.remove(j);
            self.swap_win(&mut w);
            if close {
                self.discard_window(w);
            } else {
                self.others.insert(j, w);
            }
        }
    }

    /// A window was closed: its documents go (their unsaved changes were
    /// already confirmed away) and co-edited ones keep their sessions saved
    /// for rejoining, as quitting does.
    pub(super) fn discard_window(&mut self, w: Win) {
        self.record_window_closed(w.id, &w.tabs);
        for t in &w.tabs {
            crate::persist::clear_recovery(t.uid);
            if let Some(h) = &t.collab {
                let _ = h.tx.send(crate::collab::ToWorker::Leave { end_room: false, keep: true });
            }
            if self.speech == Some(t.uid) {
                self.speech = None;
            }
        }
    }

    /// The other windows, for "Send to …": (id, label). A window's label is
    /// its name, else its documents' names (`host:list-windows`).
    pub(super) fn window_targets(&self) -> Vec<(u64, String)> {
        self.others.iter().map(|w| (w.id, window_label(w.name.as_deref(), &w.tabs))).collect()
    }

    /// Open in a new window (`None`) / Send to another window: tab `i`
    /// leaves the drawn window, which closes if that was its last document.
    pub(super) fn move_tab_to_window(&mut self, i: usize, target: Option<u64>, ctx: &egui::Context) {
        if i >= self.tabs.len() || (target.is_none() && self.tabs.len() == 1) {
            return;
        }
        let dest = match target {
            Some(id) => match self.others.iter().position(|w| w.id == id) {
                Some(k) => Some(k),
                None => return,
            },
            None => None,
        };
        if self.auto_scroll_tab.is_some() {
            self.tabs[self.active].editor.stop_auto_scroll();
            self.auto_scroll_tab = None;
        }
        if self.link_dialog.is_some() {
            self.link_dialog = None;
        }
        let tab = self.tabs.remove(i);
        let uid = tab.uid;
        self.slot_of.remove(&uid);
        self.slot_active.iter_mut().filter(|s| **s == Some(uid)).for_each(|s| *s = None);
        let last = self.tabs.is_empty();
        if !last {
            self.active = if self.active > i { self.active - 1 } else { self.active.min(self.tabs.len() - 1) };
        }
        let to = match dest {
            Some(k) => {
                let w = &mut self.others[k];
                w.tabs.push(tab);
                w.active = w.tabs.len() - 1;
                w.refocus_editor = true;
                w.id
            }
            None => {
                self.next_id += 1;
                let id = self.next_id;
                self.others.push(Win::new(id, vec![tab]));
                id
            }
        };
        ctx.send_viewport_cmd_to(self.viewport_of(to), egui::ViewportCommand::Focus);
        self.dialog_win = to;
        if last {
            // Its only document left: this window has nothing to show.
            self.close_win = true;
        }
    }

    /// The viewport showing window `id` (the main window's is the root).
    fn viewport_of(&self, id: u64) -> egui::ViewportId {
        if id == self.main_win { egui::ViewportId::ROOT } else { viewport_id(id) }
    }

    /// Close the drawn window, its changes already dealt with: the last one
    /// quits the app, any other just goes (the rest keep running).
    pub(super) fn close_this_window(&mut self, ctx: &egui::Context) {
        if self.others.is_empty() {
            ctx.send_viewport_cmd(egui::ViewportCommand::Close);
        } else {
            self.close_win = true;
        }
    }

    /// The other windows as Search Everything's `w` source lists them,
    /// most recently focused first.
    pub(super) fn window_rows(&self) -> Vec<crate::palette::WindowRow> {
        let mut v: Vec<(f64, crate::palette::WindowRow)> = self
            .others
            .iter()
            .map(|w| {
                let title = window_title(w.name.as_deref(), &w.tabs.get(w.active).map(|t| t.label()).unwrap_or_default());
                let docs: Vec<String> = w.tabs.iter().filter(|t| t.path.is_some()).map(|t| t.title.clone()).collect();
                let info = self.win_info.get(&w.id).copied().unwrap_or_default();
                let speech = self.speech.is_some_and(|s| w.tabs.iter().any(|t| t.uid == s));
                (info.last_focus, crate::palette::WindowRow { id: w.id, label: crate::palette::window_list_label(&docs, &title), title, speech, minimized: info.minimized })
            })
            .collect();
        v.sort_by(|a, b| b.0.partial_cmp(&a.0).unwrap_or(std::cmp::Ordering::Equal));
        v.into_iter().map(|x| x.1).collect()
    }

    /// Bring window `id` to the front, restoring it if it was minimized.
    pub(super) fn focus_window(&mut self, id: u64, ctx: &egui::Context) {
        let vp = self.viewport_of(id);
        ctx.send_viewport_cmd_to(vp, egui::ViewportCommand::Minimized(false));
        ctx.send_viewport_cmd_to(vp, egui::ViewportCommand::Focus);
        self.dialog_win = id;
    }

    /// Switch Window (`switchWindow`, Ctrl+Tab): in the workspace, the
    /// focused pane's doc switcher; otherwise Search Everything on the
    /// window list, stepping on when it is already there.
    pub(super) fn switch_window(&mut self, ctx: &egui::Context) {
        if self.settings.workspace {
            self.step_doc_switcher(1);
        } else if self.palette.in_window_mode() {
            self.palette.step(1);
        } else {
            self.open_palette(ctx);
            self.palette.show_windows();
        }
    }

    /// Ctrl+Shift+Tab: step back when a switcher is open (or open it, in the
    /// workspace); false when there was nothing to step.
    pub(super) fn switch_window_back(&mut self) -> bool {
        if self.settings.workspace {
            return self.step_doc_switcher(-1);
        }
        if self.palette.in_window_mode() {
            self.palette.step(-1);
            return true;
        }
        false
    }

    /// Open the focused pane's doc switcher, or step it (false with fewer than
    /// two documents in the pane).
    pub(super) fn step_doc_switcher(&mut self, dir: i32) -> bool {
        if let Some(s) = self.doc_switcher.as_mut() {
            s.step(dir);
            return true;
        }
        let slot = self.focused_slot;
        let order: Vec<u64> = self.tabs.iter().filter(|t| self.slot_of.get(&t.uid) == Some(&slot)).map(|t| t.uid).collect();
        if order.len() < 2 {
            return false;
        }
        self.doc_switcher = Some(DocSwitcher::open(order, self.slot_active[slot], dir));
        true
    }

    /// Releasing Ctrl commits the highlighted document, Esc drops the switcher
    /// (`onDocCycleKeyUp`).
    pub(super) fn doc_switcher_keys(&mut self, ctx: &egui::Context) {
        if self.doc_switcher.is_none() {
            return;
        }
        // Ctrl is held while the switcher is open, so Esc arrives with it.
        if ctx.input_mut(|i| {
            let m = i.modifiers;
            i.consume_key(m, egui::Key::Escape)
        }) {
            self.doc_switcher = None;
        } else if !ctx.input(|i| i.modifiers.command) {
            if let Some(uid) = self.doc_switcher.take().and_then(|s| s.target()) {
                self.focus_uid(uid);
                self.tabs[self.active].editor.request_focus = true;
            }
        }
    }

    /// Next / previous document in the focused pane (`cycleFocusedSlotDoc`),
    /// or in the tab bar outside the workspace.
    pub(super) fn cycle_slot_doc(&mut self, dir: i32) {
        let order: Vec<u64> = if self.settings.workspace {
            self.tabs.iter().filter(|t| self.slot_of.get(&t.uid) == Some(&self.focused_slot)).map(|t| t.uid).collect()
        } else {
            self.tabs.iter().map(|t| t.uid).collect()
        };
        if order.len() < 2 {
            return;
        }
        let cur = self.tabs[self.active].uid;
        let at = order.iter().position(|u| *u == cur).unwrap_or(0) as i32;
        let next = order[(at + dir).rem_euclid(order.len() as i32) as usize];
        self.focus_uid(next);
        self.tabs[self.active].editor.request_focus = true;
    }

    /// The overlay: the pane's documents in a list over its middle.
    pub(super) fn doc_switcher_ui(&mut self, ctx: &egui::Context) {
        let Some(s) = &self.doc_switcher else { return };
        egui::Area::new(egui::Id::new("doc-switcher")).order(egui::Order::Foreground).anchor(egui::Align2::CENTER_CENTER, [0.0, 0.0]).show(ctx, |ui| {
            egui::Frame::popup(ui.style()).show(ui, |ui| {
                ui.set_min_width(260.0);
                for (k, uid) in s.order.iter().enumerate() {
                    let label = self.tabs.iter().find(|t| t.uid == *uid).map(|t| t.label()).unwrap_or_default();
                    let _ = ui.selectable_label(k == s.idx, label);
                }
                ui.label(egui::RichText::new("Tab steps · release Ctrl to switch · Esc cancels").small().weak());
            });
        });
    }

    /// Set (or clear, with `None` / blank) a window's name (`host:window-name-set`).
    pub(super) fn set_window_name(&mut self, id: u64, name: Option<String>) {
        let name = name.map(|n| n.trim().to_string()).filter(|n| !n.is_empty());
        if id == self.win_id {
            self.win_name = name;
        } else if let Some(w) = self.others.iter_mut().find(|w| w.id == id) {
            w.name = name;
        }
    }

    /// The Name This Window… prompt (`renameWindowPrompt`).
    pub(super) fn name_prompt_ui(&mut self, ctx: &egui::Context) {
        let Some(p) = self.name_prompt.as_mut() else { return };
        let renaming = if p.win == self.win_id { self.win_name.is_some() } else { self.others.iter().any(|w| w.id == p.win && w.name.is_some()) };
        let (mut ok, mut cancel) = (false, false);
        egui::Modal::new(egui::Id::new("name-window")).show(ctx, |ui| {
            ui.heading(if renaming { "Rename this window" } else { "Name this window" });
            let r = ui.add(egui::TextEdit::singleline(&mut p.text).id(egui::Id::new("name-window-text")).hint_text("e.g. Research, Speech Doc").desired_width(300.0));
            if p.focus {
                r.request_focus();
                p.focus = false;
            }
            if r.lost_focus() && ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                ok = true;
            }
            ui.horizontal(|ui| {
                ok |= ui.button(if renaming { "Rename" } else { "Name" }).clicked();
                cancel = ui.button("Cancel").clicked();
            });
        });
        if ctx.input(|i| i.key_pressed(egui::Key::Escape)) {
            cancel = true;
        }
        if ok {
            let p = self.name_prompt.take().unwrap();
            self.set_window_name(p.win, Some(p.text));
        } else if cancel {
            self.name_prompt = None;
        }
    }

    /// The drawn window's display, as the work area Move / Snap and Arrange use.
    /// egui reports the monitor's size but not where it is or what a taskbar or
    /// menu bar takes, so the origin is guessed from where the window is (right
    /// for side-by-side monitors of one size) and the whole monitor is used.
    pub(super) fn work_area(&self) -> Option<Rect> {
        let info = self.win_info.get(&self.win_id)?;
        let m = info.monitor?;
        if m.x < 1.0 || m.y < 1.0 {
            return None;
        }
        let (cx, cy) = info.normal.map_or((0.0, 0.0), |n| (n.x + n.w / 2.0, n.y + n.h / 2.0));
        Some(Rect::new((cx / m.x).floor() * m.x, (cy / m.y).floor() * m.y, m.x, m.y))
    }

    /// Take window `id` out of full-screen / minimized / maximized (a resize
    /// is ignored until it is out); true when it had to leave one.
    fn leave_special_state(&self, id: u64, ctx: &egui::Context) -> bool {
        let info = self.win_info.get(&id).copied().unwrap_or_default();
        let vp = self.viewport_of(id);
        if info.fullscreen {
            ctx.send_viewport_cmd_to(vp, egui::ViewportCommand::Fullscreen(false));
        }
        if info.minimized {
            ctx.send_viewport_cmd_to(vp, egui::ViewportCommand::Minimized(false));
        }
        if info.maximized {
            ctx.send_viewport_cmd_to(vp, egui::ViewportCommand::Maximized(false));
        }
        info.fullscreen || info.minimized || info.maximized
    }

    /// Put window `id` in `to`, once it is out of any special state.
    fn queue_bounds(&mut self, id: u64, to: Rect, ctx: &egui::Context) {
        let wait = self.leave_special_state(id, ctx);
        let now = ctx.input(|i| i.time);
        self.pending_bounds.retain(|p| p.win != id);
        self.pending_bounds.push(PendingBounds { win: id, to, deadline: now + if wait { 2.0 } else { 0.0 } });
        ctx.request_repaint_of(self.viewport_of(id));
    }

    /// Apply the rectangles waiting for this window (called from its own pass).
    pub(super) fn apply_pending_bounds(&mut self, ctx: &egui::Context, now: f64) {
        if self.pending_bounds.is_empty() {
            return;
        }
        let info = self.win_info.get(&self.win_id).copied().unwrap_or_default();
        let still_special = info.fullscreen || info.minimized || info.maximized;
        let mut keep = Vec::new();
        for p in std::mem::take(&mut self.pending_bounds) {
            if p.win == self.win_id && (!still_special || now >= p.deadline) {
                let (r, d) = (p.to, info.decor);
                ctx.send_viewport_cmd(egui::ViewportCommand::OuterPosition(egui::pos2(r.x, r.y)));
                ctx.send_viewport_cmd(egui::ViewportCommand::InnerSize(egui::vec2((r.w - d.x).max(200.0), (r.h - d.y).max(150.0))));
            } else {
                keep.push(p);
                ctx.request_repaint();
            }
        }
        self.pending_bounds = keep;
    }

    /// Move / Snap Window (`host:place-window`): acts on the drawn window.
    pub(super) fn place_window(&mut self, req: Request, ctx: &egui::Context) {
        let (Some(area), Some(info)) = (self.work_area(), self.win_info.get(&self.win_id).copied()) else {
            self.say("Moving the window isn't available here: this display's size is unknown.", ctx);
            return;
        };
        let Some(normal) = info.normal else { return };
        let maximized = info.maximized || info.fullscreen;
        // Classify on the normal-state bounds, so a maximized window still
        // remembers (and restores to) the rectangle underneath.
        let current = placement::match_placement(normal, area, placement::MATCH_TOLERANCE_PX);
        let outcome = match req {
            Request::Move(d) => match placement::next_move(placement::move_state_for(current, maximized), d) {
                Some(o) => o,
                None => return,
            },
            Request::Place(p) => Outcome::Place(p),
            Request::Maximize => Outcome::Maximize,
            Request::Restore => Outcome::Restore,
        };
        if outcome == Outcome::Minimize {
            ctx.send_viewport_cmd(egui::ViewportCommand::Minimized(true));
            return;
        }
        // Leaving a free position for a snapped one: remember where we were.
        if current.is_none() && !maximized && outcome != Outcome::Restore {
            if let Some(i) = self.win_info.get_mut(&self.win_id) {
                i.free = Some(normal);
            }
        }
        let id = self.win_id;
        match outcome {
            Outcome::Maximize => {
                self.leave_special_state(id, ctx);
                ctx.send_viewport_cmd(egui::ViewportCommand::Maximized(true));
            }
            Outcome::Restore => {
                let saved = info.free.filter(|r| placement::rect_visible_in(*r, area, 100.0));
                match saved {
                    Some(r) => self.queue_bounds(id, r, ctx),
                    // Snapped by hand or earlier: nothing to go back to.
                    None if !maximized => self.queue_bounds(id, placement::fallback_restore_rect(area), ctx),
                    // Maximized with nothing saved: leaving it returns the window to
                    // the bounds underneath, which are left alone.
                    None => {
                        self.leave_special_state(id, ctx);
                    }
                }
            }
            Outcome::Place(p) => self.queue_bounds(id, placement::placement_rect(area, p), ctx),
            Outcome::Minimize => {}
        }
    }

    /// Arrange Windows in the three-pane workspace (`arrangeForSpeech`): slots,
    /// not windows. The speech doc goes to the outer slot on its side, every
    /// other document stacks in the middle one, and the two share the width.
    /// Without a speech doc everything stacks in the middle.
    fn arrange_slots(&mut self) {
        let split = ArrangedSplit::new(self.settings.arrange_speech_left, placement::speech_pct_or_default(self.settings.arrange_speech_pct));
        let speech = self.speech_idx().map(|i| self.tabs[i].uid);
        let on_top = self.tabs[self.active].uid;
        self.slot_expanded = None;
        self.slot_hidden = [false; 3];
        let docs_top = split.assign(&self.tabs.iter().map(|t| t.uid).collect::<Vec<_>>(), speech, on_top, &mut self.slot_of);
        self.slot_active = [None; 3];
        self.slot_active[split.speech] = speech;
        self.slot_active[split.docs] = docs_top;
        self.arranged = Some(split);
        if let Some(u) = docs_top.or(speech) {
            self.focus_uid(u);
            self.sync_slots();
            if let Some(i) = self.tab_index(u) {
                self.tabs[i].editor.request_focus = true;
            }
        }
    }

    /// Arrange Windows (`host:arrange-windows`, Verbatim's Window Arranger): the
    /// speech doc's window takes one side of this window's display, every other
    /// window the other side (all the same rectangle, stacked), and this window
    /// ends up in front.
    pub(super) fn arrange_windows(&mut self, ctx: &egui::Context) {
        if self.settings.workspace {
            self.arrange_slots();
            return;
        }
        let Some(area) = self.work_area() else {
            self.say("Arranging windows isn't available here: this display's size is unknown.", ctx);
            return;
        };
        let holds = |tabs: &[Tab], f: &dyn Fn(&Tab) -> bool| tabs.iter().any(f);
        let find = |this: &Self, f: &dyn Fn(&Tab) -> bool| -> Option<u64> {
            if holds(&this.tabs, f) {
                return Some(this.win_id);
            }
            this.others.iter().find(|w| holds(&w.tabs, f)).map(|w| w.id)
        };
        // The registered speech doc's window, else (Verbatim's own fallback) one
        // holding a document whose name says "speech".
        let mut speech_win = self.speech.and_then(|s| find(self, &|t: &Tab| t.uid == s));
        if speech_win.is_none() {
            speech_win = find(self, &|t: &Tab| t.title.to_lowercase().contains("speech"));
        }
        let (speech, docs) = placement::arrangement_rects(area, !self.settings.arrange_speech_left, placement::speech_pct_or_default(self.settings.arrange_speech_pct));
        let ids: Vec<u64> = std::iter::once(self.win_id).chain(self.others.iter().map(|w| w.id)).collect();
        for id in ids {
            self.queue_bounds(id, if Some(id) == speech_win { speech } else { docs }, ctx);
        }
        ctx.send_viewport_cmd(egui::ViewportCommand::Focus);
        if speech_win.is_none() {
            self.say("No speech doc yet — every window went to the docs side. Mark a speech doc first.", ctx);
        }
    }

    /// The speech doc's index in the drawn window, if it is here.
    pub(super) fn speech_idx(&self) -> Option<usize> {
        let s = self.speech?;
        self.tabs.iter().position(|t| t.uid == s)
    }
}

/// How Arrange Windows split the workspace (`slotPlanForSpeech`): the speech
/// doc's slot, everyone else's, and the speech doc's share of the width.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct ArrangedSplit {
    speech: usize,
    docs: usize,
    pct: u32,
}

impl ArrangedSplit {
    fn new(speech_left: bool, pct: u32) -> Self {
        ArrangedSplit { speech: if speech_left { 0 } else { 2 }, docs: 1, pct: pct.clamp(10, 90) }
    }

    /// Whether the slots on screen are exactly this split's two.
    pub fn fits(&self, shown: &[usize]) -> bool {
        shown.len() == 2 && shown.contains(&self.speech) && shown.contains(&self.docs)
    }

    /// Each shown slot's share of the width, left to right.
    pub fn shares(&self, shown: &[usize]) -> [f32; 2] {
        let speech = self.pct as f32 / 100.0;
        if shown[0] == self.speech { [speech, 1.0 - speech] } else { [1.0 - speech, speech] }
    }

    /// Put every document in its slot; the one to show in the docs slot (the
    /// one that was in front, unless that is the speech doc).
    fn assign(&self, uids: &[u64], speech: Option<u64>, on_top: u64, slot_of: &mut std::collections::HashMap<u64, usize>) -> Option<u64> {
        let was_docs = |u: &u64, s: &std::collections::HashMap<u64, usize>| s.get(u) == Some(&self.docs);
        let docs: Vec<u64> = uids.iter().copied().filter(|u| Some(*u) != speech).collect();
        let shown = if docs.contains(&on_top) { Some(on_top) } else { docs.iter().rev().find(|u| was_docs(u, slot_of)).or(docs.last()).copied() };
        for u in uids {
            slot_of.insert(*u, if Some(*u) == speech { self.speech } else { self.docs });
        }
        shown
    }
}

/// The OS window that shows window `id` (the main window is the root).
pub(super) fn viewport_id(id: u64) -> egui::ViewportId {
    egui::ViewportId::from_hash_of(("cardmirror-window", id))
}

/// A window's name in lists: its own name, else its documents' names.
pub(super) fn window_label(name: Option<&str>, tabs: &[Tab]) -> String {
    if let Some(n) = name.filter(|n| !n.trim().is_empty()) {
        return n.to_string();
    }
    let names: Vec<String> = tabs.iter().map(|t| t.title.clone()).collect();
    let mut s = names.join(", ");
    if s.chars().count() > 60 {
        s = format!("{}…", s.chars().take(59).collect::<String>().trim_end());
    }
    if s.is_empty() { "Untitled window".into() } else { s }
}

/// A document's menu: "Open in a new window" (when its window has others
/// left) and "Send to …" each other window (the desktop's move tray).
pub(super) fn window_menu_items(ui: &mut egui::Ui, can_new: bool, targets: &[(u64, String)], mut pick: impl FnMut(Option<u64>)) {
    if can_new && ui.button("Open in a new window").clicked() {
        pick(None);
        ui.close();
    }
    for (id, label) in targets {
        if ui.button(format!("Send to {label}")).clicked() {
            pick(Some(*id));
            ui.close();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Format;
    use crate::editor::Editor;
    use cardmirror_core::Doc;

    #[test]
    fn arranging_slots_puts_the_speech_doc_on_its_side_and_the_rest_in_the_middle() {
        let mut slots = std::collections::HashMap::from([(1, 0), (2, 1), (3, 2), (4, 2)]);
        let right = ArrangedSplit::new(false, 60);
        // The speech doc was in front: the middle keeps showing what it showed.
        assert_eq!(right.assign(&[1, 2, 3, 4], Some(1), 1, &mut slots), Some(2));
        assert_eq!((slots[&1], slots[&2], slots[&3], slots[&4]), (2, 1, 1, 1));
        assert!(right.fits(&[1, 2]) && !right.fits(&[0, 1]) && !right.fits(&[0, 1, 2]) && !right.fits(&[1]));
        assert_eq!(right.shares(&[1, 2]).map(|s| (s * 100.0).round()), [40.0, 60.0]);
        let left = ArrangedSplit::new(true, 95);
        assert_eq!(left.assign(&[1, 2, 3, 4], Some(1), 3, &mut slots), Some(3), "the document in front stays in front");
        assert_eq!(slots[&1], 0);
        assert_eq!(left.shares(&[0, 1])[0], 0.9, "never more than nine tenths");
        // Nothing marked: everything in the middle.
        assert_eq!(left.assign(&[1, 2], None, 2, &mut slots), Some(2));
        assert_eq!((slots[&1], slots[&2]), (1, 1));
        // Only the speech doc is open.
        assert_eq!(left.assign(&[1], Some(1), 1, &mut slots), None);
    }

    fn tab(title: &str, uid: u64) -> Tab {
        Tab::new(Editor::new(Doc::default(), eframe::egui::Id::new(("t", uid))), None, Format::Docx, title.into(), uid, false)
    }

    #[test]
    fn label_is_the_name_else_the_documents() {
        let tabs = vec![tab("a.docx", 1), tab("b.docx", 2)];
        assert_eq!(window_label(None, &tabs), "a.docx, b.docx");
        assert_eq!(window_label(Some("Speech"), &tabs), "Speech");
        // A blank name falls back to the documents, like the desktop.
        assert_eq!(window_label(Some("  "), &tabs), "a.docx, b.docx");
        assert_eq!(window_label(None, &[]), "Untitled window");
        let long = vec![tab(&"x".repeat(80), 3)];
        let l = window_label(None, &long);
        assert!(l.ends_with('…') && l.chars().count() <= 60);
    }

    #[test]
    fn the_doc_switcher_opens_one_step_from_the_visible_doc_and_wraps() {
        let order = vec![10, 11, 12];
        // Forward from the first lands on the second; from the last wraps to the first.
        assert_eq!(DocSwitcher::open(order.clone(), Some(10), 1).target(), Some(11));
        assert_eq!(DocSwitcher::open(order.clone(), Some(12), 1).target(), Some(10));
        // Backward from the first wraps to the last.
        assert_eq!(DocSwitcher::open(order.clone(), Some(10), -1).target(), Some(12));
        // An unknown visible doc counts as the first.
        assert_eq!(DocSwitcher::open(order.clone(), None, 1).target(), Some(11));
        let mut s = DocSwitcher::open(order, Some(10), 1);
        s.step(1);
        assert_eq!(s.target(), Some(12));
        s.step(1);
        assert_eq!(s.target(), Some(10));
        s.step(-1);
        assert_eq!(s.target(), Some(12));
    }

    #[test]
    fn a_named_window_keeps_its_name_as_the_title() {
        assert_eq!(window_title(None, "a.docx"), "a.docx — CardMirror");
        assert_eq!(window_title(Some("Speech Doc"), "a.docx"), "Speech Doc");
        assert_eq!(window_title(Some("   "), "a.docx"), "a.docx — CardMirror");
    }

    #[test]
    fn a_new_window_starts_with_its_documents_and_focus() {
        let w = Win::new(7, vec![tab("a.docx", 1)]);
        assert_eq!((w.id, w.tabs.len(), w.active), (7, 1, 0));
        assert!(w.refocus_editor && !w.find_open && w.confirm_close.is_none() && !w.allow_close);
    }
}
