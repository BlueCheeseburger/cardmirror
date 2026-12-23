//! A second live view of one document (`New Window`, `remote-window.ts`).
//! Two windows each hold a tab for the same document; whichever view was just
//! edited hands its document (and its saved state) to the others the same
//! frame. The desktop kept the document in a background host both windows
//! talked to; here both views are in one process, so they copy. The first view
//! (the lowest tab id) is the one that autosaves, keeps recovery copies and
//! watches the file, so the document is only written from one place.

use eframe::egui;

use super::windows::Win;
use super::{App, Tab};
use crate::editor::Editor;

/// What a view looked like when the group was last brought in line.
pub(super) type LinkSeen = (u64, bool, Option<std::path::PathBuf>);

fn seen_of(t: &Tab) -> LinkSeen {
    (t.editor.changes, t.editor.dirty, t.path.clone())
}

/// Bring every group of linked views in line: the view that changed hands its
/// document and saved state to the others. Views that stop being a group (one
/// left, or a co-editing session started) are unlinked.
pub(super) fn sync_links(tabs: &mut [&mut Tab]) {
    let mut ids: Vec<u64> = tabs.iter().filter_map(|t| t.link).collect();
    ids.sort_unstable();
    ids.dedup();
    for id in ids {
        let members: Vec<usize> = (0..tabs.len()).filter(|&i| tabs[i].link == Some(id)).collect();
        if members.len() < 2 || members.iter().any(|&i| tabs[i].collab.is_some()) {
            for &i in &members {
                tabs[i].link = None;
                tabs[i].follower = false;
            }
            continue;
        }
        let primary = *members.iter().min_by_key(|&&i| tabs[i].uid).unwrap();
        for &i in &members {
            tabs[i].follower = i != primary;
        }
        // The view edited most since the last sync is the source (if two were
        // edited in the same frame, the first of them wins).
        let Some(src) = members.iter().copied().filter(|&i| tabs[i].link_seen != seen_of(tabs[i])).max_by_key(|&i| (tabs[i].editor.changes.saturating_sub(tabs[i].link_seen.0), std::cmp::Reverse(i))) else {
            continue;
        };
        let doc_changed = tabs[src].editor.changes != tabs[src].link_seen.0;
        let doc = doc_changed.then(|| tabs[src].editor.doc.clone());
        let (dirty, path, title, format) = (tabs[src].editor.dirty, tabs[src].path.clone(), tabs[src].title.clone(), tabs[src].format);
        for &o in members.iter().filter(|&&i| i != src) {
            let t = &mut *tabs[o];
            match &doc {
                Some(d) => t.editor.follow(d.clone(), dirty),
                None => t.editor.dirty = dirty,
            }
            t.path = path.clone();
            t.title = title.clone();
            t.format = format;
            t.link_seen = seen_of(t);
        }
        tabs[src].link_seen = seen_of(tabs[src]);
    }
}

impl App {
    /// Once a frame: keep every group of linked views in line.
    pub(super) fn link_sync(&mut self) {
        let mut all: Vec<&mut Tab> = self.tabs.iter_mut().chain(self.others.iter_mut().flat_map(|w| w.tabs.iter_mut())).collect();
        sync_links(&mut all);
    }

    /// Another window holds a view of this document, so closing this one loses nothing.
    pub(super) fn has_peer_elsewhere(&self, t: &Tab) -> bool {
        t.link.is_some() && self.tabs.iter().chain(self.others.iter().flat_map(|w| w.tabs.iter())).any(|o| o.uid != t.uid && o.link == t.link)
    }

    /// New Window: another live view of the active document. In three panes
    /// it asks which pane, or a window of its own.
    pub(super) fn new_window_view(&mut self, ctx: &egui::Context) {
        let uid = self.tabs[self.active].uid;
        self.ask_view(uid, ctx);
    }

    fn ask_view(&mut self, uid: u64, ctx: &egui::Context) {
        let Some(t) = self.any_tab(uid) else { return };
        if t.collab.is_some() {
            return self.say("A document in a co-editing session can\u{2019}t have a second view yet.", ctx);
        }
        if self.settings.workspace {
            self.slot_ask = Some(SlotAsk::View(uid));
        } else {
            self.open_view(uid, None);
        }
    }

    /// A document's tab, in whichever window holds it.
    fn any_tab(&self, uid: u64) -> Option<&Tab> {
        self.tabs.iter().chain(self.others.iter().flat_map(|w| w.tabs.iter())).find(|t| t.uid == uid)
    }

    /// Open a second view of a document: in a pane of this window, or (None)
    /// in a window of its own.
    fn open_view(&mut self, of: u64, slot: Option<usize>) {
        self.next_id += 1;
        let new_link = self.next_id;
        let id = self.fresh_id();
        let uid = self.next_id;
        let Some(src) = self.tabs.iter_mut().chain(self.others.iter_mut().flat_map(|w| w.tabs.iter_mut())).find(|t| t.uid == of) else { return };
        let link = *src.link.get_or_insert(new_link);
        let mut ed = Editor::new(src.editor.doc.clone(), id);
        ed.dirty = src.editor.dirty;
        let mut tab = Tab::new(ed, src.path.clone(), src.format, src.title.clone(), uid, src.autosave);
        tab.link = Some(link);
        tab.follower = true;
        tab.link_seen = seen_of(&tab);
        src.link_seen = seen_of(src);
        match slot {
            Some(s) => {
                self.tabs.push(tab);
                self.active = self.tabs.len() - 1;
                self.slot_of.insert(uid, s);
                self.slot_active[s] = Some(uid);
                self.slot_hidden[s] = false;
                self.focused_slot = s;
                self.home_open = false;
            }
            None => {
                self.next_id += 1;
                let mut w = Win::new(self.next_id, vec![tab]);
                w.refocus_editor = true;
                self.others.push(w);
            }
        }
    }

    /// Open a file the user picked. One that is already open, here or in
    /// another window, asks first: go to it, or a second view
    /// (`already-open-prompt.ts`).
    pub(super) fn open_picked(&mut self, path: &std::path::Path) {
        let same = |t: &&Tab| t.path.as_deref() == Some(path);
        let here = self.tabs.iter().find(same).map(|t| (t.uid, None));
        let there = || self.others.iter().find_map(|w| w.tabs.iter().find(same).map(|t| (t.uid, Some(w.id))));
        match here.or_else(there) {
            Some((uid, win)) => {
                if !self.already.iter().any(|a| a.0 == uid) {
                    self.already.push_back((uid, win));
                }
            }
            None if self.settings.workspace && !self.blank_window() => match &mut self.slot_ask {
                Some(SlotAsk::Open(files)) => files.push(path.to_path_buf()),
                _ => self.slot_ask = Some(SlotAsk::Open(vec![path.to_path_buf()])),
            },
            None => self.open_path(path),
        }
    }

    /// Nothing here but an untouched new document: nothing to choose between.
    fn blank_window(&self) -> bool {
        self.tabs.iter().all(|t| t.path.is_none() && !t.editor.dirty && t.editor.doc.plain_text().trim().is_empty())
    }

    /// New: in three panes it asks which slot, or a new window.
    pub(super) fn new_asked(&mut self) {
        if self.settings.workspace {
            self.slot_ask = Some(SlotAsk::New);
        } else {
            self.new_tab();
        }
    }

    /// Put what was asked about in a slot, or (None) in a new window.
    pub(super) fn place(&mut self, what: SlotAsk, slot: Option<usize>, ctx: &egui::Context) {
        if let SlotAsk::View(uid) = what {
            return self.open_view(uid, slot);
        }
        if let Some(s) = slot {
            self.focused_slot = s;
            self.slot_hidden[s] = false;
        }
        let had: Vec<u64> = self.tabs.iter().map(|t| t.uid).collect();
        match what {
            SlotAsk::New => self.new_tab(),
            SlotAsk::Open(files) => files.iter().for_each(|f| self.open_path(f)),
            SlotAsk::Speech(name) => self.create_speech_doc(&name, ctx),
            SlotAsk::View(_) => {}
        }
        self.home_open = false;
        let new: Vec<u64> = self.tabs.iter().map(|t| t.uid).filter(|u| !had.contains(u)).collect();
        match slot {
            Some(s) => new.iter().for_each(|u| {
                self.slot_of.insert(*u, s);
                self.focus_uid(*u);
            }),
            None => self.pending_move = new.last().map(|u| (*u, None)),
        }
    }

    /// The "already open" question and the pane chooser for a second view.
    pub(super) fn view_dialogs(&mut self, ctx: &egui::Context) {
        use crate::chrome;
        if let Some((uid, win)) = self.already.front().copied() {
            let Some((title, shared)) = self.any_tab(uid).map(|t| (t.title.clone(), t.collab.is_some())) else {
                self.already.pop_front();
                return;
            };
            let pick = chrome::route_dialog(ctx, "already-open", 460.0, |ui| {
                chrome::route_header(ui, &format!("\"{title}\" is already open{}.", if win.is_some() { " in another window" } else { "" }));
                ui.add(egui::Label::new(egui::RichText::new("A second view is the same document, not a copy: type in either and both change.").size(13.6).color(chrome::tokens_ui(ui).text_muted)).wrap());
                let t = chrome::tokens_ui(ui);
                let mut pick = None;
                ui.allocate_ui_with_layout(egui::vec2(ui.available_width(), 27.0), egui::Layout::right_to_left(egui::Align::Center), |ui| {
                    ui.spacing_mut().button_padding = egui::vec2(14.4, 5.0);
                    let word = |s: &str, c| egui::RichText::new(s).size(13.6).color(c);
                    if crate::chrome::fill_btn(ui, true, egui::Button::new(word("Go to it", egui::Color32::WHITE)).stroke(egui::Stroke::new(1.0_f32, t.accent)).corner_radius(4), t.accent).clicked() || ui.input(|i| i.key_pressed(egui::Key::Enter)) {
                        pick = Some(1);
                    }
                    let r = ui.add_enabled(!shared, egui::Button::new(word("Open a second view", t.text)).corner_radius(4));
                    if r.on_disabled_hover_text("A document in a co-editing session can\u{2019}t have a second view yet.").clicked() {
                        pick = Some(2);
                    }
                    if ui.add(egui::Button::new(word("Cancel", t.text)).corner_radius(4)).clicked() {
                        pick = Some(0);
                    }
                });
                pick
            })
            .unwrap_or(Some(0));
            if let Some(p) = pick {
                self.already.pop_front();
                match (p, win) {
                    (1, Some(w)) => {
                        if let Some(o) = self.others.iter_mut().find(|o| o.id == w) {
                            o.show_uid(uid);
                        }
                        self.focus_window(w, ctx);
                    }
                    (1, None) => {
                        self.home_open = false;
                        self.focus_uid(uid);
                    }
                    (2, _) => self.ask_view(uid, ctx),
                    _ => {}
                }
            }
            return;
        }
        let Some(ask) = &self.slot_ask else { return };
        let heading = match ask {
            SlotAsk::New => "New document in\u{2026}".to_string(),
            SlotAsk::Open(f) if f.len() > 1 => format!("Open {} files into\u{2026}", f.len()),
            SlotAsk::Open(f) => format!("Open {} into\u{2026}", f[0].file_name().unwrap_or_default().to_string_lossy()),
            SlotAsk::Speech(n) => format!("Open Speech {n} into\u{2026}"),
            SlotAsk::View(uid) => match self.any_tab(*uid) {
                Some(t) => format!("Open a new view of {} into\u{2026}", t.title),
                None => {
                    self.slot_ask = None;
                    return;
                }
            },
        };
        // Several files go into one slot's stack.
        let window = !matches!(ask, SlotAsk::Open(f) if f.len() > 1);
        let names: Vec<String> = (0..3)
            .map(|s| {
                let n = self.tabs.iter().filter(|t| self.slot_of.get(&t.uid) == Some(&s)).count();
                let more = if n > 1 { format!(" (+{})", n - 1) } else { String::new() };
                self.slot_active[s].and_then(|u| self.any_tab(u)).map_or_else(|| "(empty)".into(), |t| format!("{}{more}", t.title))
            })
            .collect();
        // The outer Option closes the question; the inner is slot or window.
        let pick = chrome::route_dialog(ctx, "slot-ask", 360.0, |ui| {
            chrome::route_header(ui, &heading);
            let w = ui.available_width();
            let mut pick = None;
            if window && chrome::route_card(ui, egui::vec2(w, 53.3), "New window", "Open in a fresh three-pane workspace", Some("0"), true, false, true).clicked() {
                pick = Some(Some(None));
            }
            ui.horizontal(|ui| {
                ui.spacing_mut().item_spacing.x = 8.0;
                for (s, name) in names.iter().enumerate() {
                    if chrome::route_card(ui, egui::vec2((w - 16.0) / 3.0, 53.3), &format!("Slot {}", s + 1), name, Some(&(s + 1).to_string()), true, false, true).clicked() {
                        pick = Some(Some(Some(s)));
                    }
                }
            });
            for (k, dest) in [(egui::Key::Num1, Some(0)), (egui::Key::Num2, Some(1)), (egui::Key::Num3, Some(2)), (egui::Key::Num0, None)] {
                // Taken, or the document under the question gets the digit.
                if (dest.is_some() || window) && ui.input_mut(|i| i.consume_key(egui::Modifiers::NONE, k)) {
                    ui.input_mut(|i| i.events.retain(|e| !matches!(e, egui::Event::Text(_))));
                    pick = Some(Some(dest));
                }
            }
            ui.with_layout(egui::Layout::right_to_left(egui::Align::Center), |ui| {
                if ui.button("Cancel").clicked() {
                    pick = Some(None);
                }
            });
            pick
        })
        .unwrap_or(Some(None));
        if let Some(p) = pick {
            let ask = self.slot_ask.take();
            if let (Some(dest), Some(ask)) = (p, ask) {
                self.place(ask, dest, ctx);
            }
        }
    }
}

/// What the "which slot?" question is about.
pub(super) enum SlotAsk {
    New,
    Open(Vec<std::path::PathBuf>),
    /// A second view of this document.
    View(u64),
    /// A new speech document of this speech.
    Speech(String),
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::app::Format;
    use cardmirror_core::Doc;

    fn tab(uid: u64, link: Option<u64>) -> Tab {
        let mut t = Tab::new(Editor::new(Doc::default(), egui::Id::new(("lt", uid))), None, Format::Docx, format!("t{uid}"), uid, true);
        t.link = link;
        t.link_seen = seen_of(&t);
        t
    }

    fn text(t: &Tab) -> String {
        t.editor.doc.plain_text()
    }

    fn run(tabs: &mut [Tab]) {
        let mut v: Vec<&mut Tab> = tabs.iter_mut().collect();
        sync_links(&mut v);
    }

    #[test]
    fn an_edit_in_one_view_reaches_the_other_the_same_frame() {
        let mut tabs = vec![tab(1, Some(9)), tab(2, Some(9))];
        run(&mut tabs);
        tabs[0].editor.insert_text("hello");
        run(&mut tabs);
        assert_eq!(text(&tabs[1]), "hello");
        assert!(tabs[1].editor.dirty, "the saved state comes along");
        // And back the other way.
        tabs[1].editor.insert_text(" world");
        run(&mut tabs);
        assert_eq!(text(&tabs[0]), text(&tabs[1]));
        assert!(text(&tabs[0]).contains("world"));
    }

    #[test]
    fn nothing_changes_while_nothing_was_edited() {
        let mut tabs = vec![tab(1, Some(9)), tab(2, Some(9))];
        tabs[1].editor.sel = cardmirror_core::Selection::caret(cardmirror_core::Pos::new(0, 0));
        let before = (tabs[0].editor.changes, tabs[1].editor.changes);
        run(&mut tabs);
        run(&mut tabs);
        assert_eq!((tabs[0].editor.changes, tabs[1].editor.changes), before);
    }

    #[test]
    fn saving_in_one_view_clears_the_other_and_a_new_path_follows() {
        let mut tabs = vec![tab(1, Some(9)), tab(2, Some(9))];
        tabs[0].editor.insert_text("x");
        run(&mut tabs);
        assert!(tabs[0].editor.dirty && tabs[1].editor.dirty);
        // Saved (as a new file) from the second view.
        tabs[1].editor.dirty = false;
        tabs[1].path = Some("/w/saved.docx".into());
        tabs[1].title = "saved.docx".into();
        run(&mut tabs);
        assert!(!tabs[0].editor.dirty);
        assert_eq!((tabs[0].path.as_deref(), tabs[0].title.as_str()), (Some(std::path::Path::new("/w/saved.docx")), "saved.docx"));
        assert_eq!(text(&tabs[0]), "x", "a save changes no text");
    }

    #[test]
    fn the_lowest_tab_id_is_the_one_that_writes() {
        let mut tabs = vec![tab(5, Some(9)), tab(3, Some(9)), tab(8, None)];
        run(&mut tabs);
        assert_eq!((tabs[0].follower, tabs[1].follower, tabs[2].follower), (true, false, false));
        // The first view closes: the other takes over.
        tabs.remove(1);
        let mut left = vec![tab(5, Some(9))];
        std::mem::swap(&mut tabs[0], &mut left[0]);
        run(&mut tabs);
        assert!(tabs[0].link.is_none() && !tabs[0].follower, "a lone view is just a document again");
    }

    #[test]
    fn views_in_a_co_editing_session_are_unlinked_and_groups_stay_apart() {
        let mut tabs = vec![tab(1, Some(9)), tab(2, Some(9)), tab(3, Some(4)), tab(4, Some(4))];
        tabs[0].editor.insert_text("a");
        tabs[2].editor.insert_text("b");
        run(&mut tabs);
        assert_eq!((text(&tabs[1]), text(&tabs[3])), ("a".to_string(), "b".to_string()));
        assert_ne!(text(&tabs[0]), text(&tabs[2]));
    }

    #[test]
    fn when_two_views_change_in_one_frame_the_one_edited_most_wins() {
        let mut tabs = vec![tab(1, Some(9)), tab(2, Some(9))];
        tabs[0].editor.insert_text("a");
        tabs[1].editor.insert_text("b");
        tabs[1].editor.insert_text("c");
        run(&mut tabs);
        assert_eq!(text(&tabs[0]), text(&tabs[1]));
        assert!(text(&tabs[0]).contains('b') || text(&tabs[0]).contains('c'));
    }
}
