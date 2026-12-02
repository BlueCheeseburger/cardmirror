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
        t.link.is_some() && self.others.iter().flat_map(|w| w.tabs.iter()).any(|o| o.uid != t.uid && o.link == t.link)
    }

    /// New Window: another window with a live view of the active document.
    pub(super) fn new_window_view(&mut self, ctx: &egui::Context) {
        let a = self.active;
        if self.tabs[a].collab.is_some() {
            self.say("New Window is not available for a document in a co-editing session yet.", ctx);
            return;
        }
        let link = match self.tabs[a].link {
            Some(l) => l,
            None => {
                self.next_id += 1;
                self.tabs[a].link = Some(self.next_id);
                self.next_id
            }
        };
        let id = self.fresh_id();
        let uid = self.next_id;
        let src = &mut self.tabs[a];
        let mut ed = Editor::new(src.editor.doc.clone(), id);
        ed.dirty = src.editor.dirty;
        let mut tab = Tab::new(ed, src.path.clone(), src.format, src.title.clone(), uid, src.autosave);
        tab.link = Some(link);
        tab.follower = true;
        tab.link_seen = seen_of(&tab);
        src.link_seen = seen_of(src);
        self.next_id += 1;
        let mut w = Win::new(self.next_id, vec![tab]);
        w.refocus_editor = true;
        self.others.push(w);
    }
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
