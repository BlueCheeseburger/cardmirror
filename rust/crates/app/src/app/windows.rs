//! Several windows in one process (the desktop's `BrowserWindow`s).
//!
//! `App` keeps the window being drawn in its own fields (`tabs`, `active`,
//! the workspace slots, the find bar, …), so the rest of the app reads like
//! a single-window app. The other windows wait in `App::others` as [`Win`]s
//! and are swapped in around their own viewport's draw.

use super::{App, CloseRequest, Tab};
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
    pub(super) auto_scroll_tab: Option<usize>,
    pub(super) find_open: bool,
    pub(super) find_text: String,
    pub(super) replace_text: String,
    pub(super) focus_find: bool,
    pub(super) link_dialog: Option<(usize, crate::editor::LinkRequest, String, String)>,
    pub(super) refocus_editor: bool,
    pub(super) confirm_close: Option<CloseRequest>,
    pub(super) allow_close: bool,
}

impl Win {
    pub(super) fn new(id: u64, tabs: Vec<Tab>) -> Self {
        Win {
            id,
            name: None,
            tabs,
            active: 0,
            slot_of: Default::default(),
            slot_active: [None; 3],
            focused_slot: 0,
            auto_scroll_tab: None,
            find_open: false,
            find_text: String::new(),
            replace_text: String::new(),
            focus_find: false,
            link_dialog: None,
            refocus_editor: true,
            confirm_close: None,
            allow_close: false,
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
        swap(&mut self.auto_scroll_tab, &mut w.auto_scroll_tab);
        swap(&mut self.find_open, &mut w.find_open);
        swap(&mut self.find_text, &mut w.find_text);
        swap(&mut self.replace_text, &mut w.replace_text);
        swap(&mut self.focus_find, &mut w.focus_find);
        swap(&mut self.link_dialog, &mut w.link_dialog);
        swap(&mut self.refocus_editor, &mut w.refocus_editor);
        swap(&mut self.confirm_close, &mut w.confirm_close);
        swap(&mut self.allow_close, &mut w.allow_close);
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
        let t = ctx.input(|i| i.time);
        self.recovery_due = t - self.last_recovery_tick > 20.0;
        if self.recovery_due {
            self.last_recovery_tick = t;
        }
    }

    /// Draw the window whose state is in `App`'s fields, in `ctx`'s viewport.
    pub(super) fn window_pass(&mut self, ctx: &egui::Context, dialogs: u64) {
        if self.tabs.is_empty() {
            self.new_tab();
        }
        if ctx.input(|i| i.viewport().focused == Some(true)) {
            self.dialog_win = self.win_id;
        }
        if std::mem::take(&mut self.refocus_editor) {
            let id = self.tabs[self.active].editor.id;
            ctx.memory_mut(|m| m.request_focus(id));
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

    /// The speech doc's index in the drawn window, if it is here.
    pub(super) fn speech_idx(&self) -> Option<usize> {
        let s = self.speech?;
        self.tabs.iter().position(|t| t.uid == s)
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
    fn a_new_window_starts_with_its_documents_and_focus() {
        let w = Win::new(7, vec![tab("a.docx", 1)]);
        assert_eq!((w.id, w.tabs.len(), w.active), (7, 1, 0));
        assert!(w.refocus_editor && !w.find_open && w.confirm_close.is_none() && !w.allow_close);
    }
}
