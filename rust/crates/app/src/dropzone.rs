//! The dropzone shelf (`dropzone-store.ts`, `dropzone-ui.ts`,
//! `dropzone-send.ts`): Ctrl+` parks the card, section or selection at the
//! cursor; the shelf lists what's parked, to insert, preview, copy or
//! remove. Like the desktop app's, it lasts until the app quits.

use cardmirror_core::{cites, Doc, Kind, Para};
use eframe::egui::{self, RichText};

use crate::display::Display;
use crate::editor::{Editor, RichClipboard};

pub struct Item {
    pub id: u64,
    pub label: String,
    pub kind: &'static str,
    pub paras: Vec<Para>,
}

#[derive(Default)]
pub struct Dropzone {
    pub items: Vec<Item>,
    pub open: bool,
    next_id: u64,
    /// The item being previewed, its read-only view, and read mode.
    preview: Option<(u64, Editor)>,
    pub preview_read_mode: bool,
}

/// `sendPieceRank`: headings lead pieces; body paragraphs follow.
fn rank(p: &Para) -> Option<u8> {
    p.kind.outline_level()
}

/// `splitSendSlice`: a new piece at each heading at or above the current
/// piece's lead, so a block keeps its cards and two blocks come apart.
pub fn split_pieces(paras: &[Para]) -> Vec<Vec<Para>> {
    let mut pieces: Vec<Vec<Para>> = Vec::new();
    let mut lead = u8::MAX;
    for p in paras {
        let r = rank(p);
        match (pieces.last_mut(), r) {
            (Some(cur), r) if !r.is_some_and(|r| r <= lead) => cur.push(p.clone()),
            _ => {
                pieces.push(vec![p.clone()]);
                lead = r.unwrap_or(u8::MAX);
            }
        }
    }
    pieces
}

fn clip(s: &str) -> String {
    let s = s.split_whitespace().collect::<Vec<_>>().join(" ");
    if s.chars().count() > 120 { format!("{}…", s.chars().take(118).collect::<String>()) } else { s }
}

/// `deriveDropzoneLabel` and the row's type.
pub fn label_for(paras: &[Para]) -> (String, &'static str) {
    let Some(first) = paras.first() else { return ("(item)".into(), "text") };
    match first.kind {
        Kind::Tag => {
            let tag = first.text().trim().to_string();
            let cite = cites::collect_cite_text(paras).trim().to_string();
            let l = match (tag.is_empty(), cite.is_empty()) {
                (false, false) => format!("{tag} | {cite}"),
                (false, true) => tag,
                (true, false) => cite,
                _ => "(card)".into(),
            };
            (clip(&l), "card")
        }
        Kind::Analytic => (clip(&first.text()).pipe_or("(analytic)"), "analytic_unit"),
        Kind::Pocket | Kind::Hat | Kind::Block => {
            let kind = match first.kind {
                Kind::Pocket => "pocket",
                Kind::Hat => "hat",
                _ => "block",
            };
            (clip(&first.text()).pipe_or(&format!("({kind})")), kind)
        }
        _ => {
            let t = paras.iter().map(|p| p.text()).collect::<Vec<_>>().join(" ");
            let kind = match first.kind {
                Kind::Undertag => "undertag",
                Kind::Normal if first.has_cite() => "cite_paragraph",
                _ => "paragraph",
            };
            (clip(&t).pipe_or("(item)"), kind)
        }
    }
}

trait PipeOr {
    fn pipe_or(self, d: &str) -> String;
}

impl PipeOr for String {
    fn pipe_or(self, d: &str) -> String {
        if self.trim().is_empty() { d.to_string() } else { self }
    }
}

/// The row's three-letter type chip (`typeBadge`).
pub fn badge(kind: &str) -> &'static str {
    match kind {
        "pocket" => "POC",
        "hat" => "HAT",
        "block" => "BLK",
        "card" => "CRD",
        "analytic_unit" => "ANL",
        "cite_paragraph" => "CIT",
        "undertag" => "UND",
        "paragraph" | "text" => "TXT",
        _ => "ITM",
    }
}

impl Dropzone {
    /// Park pieces on the shelf; returns how many.
    pub fn add(&mut self, paras: &[Para]) -> usize {
        let pieces = split_pieces(paras);
        for p in &pieces {
            let (label, kind) = label_for(p);
            self.next_id += 1;
            self.items.push(Item { id: self.next_id, label, kind, paras: p.clone() });
        }
        pieces.len()
    }

    /// The shelf, above the bottom bar. Returns an item to insert, or text to copy.
    pub fn shelf_ui(&mut self, ui: &mut egui::Ui) -> Option<Vec<Para>> {
        let mut insert = None;
        let mut remove = None;
        let mut preview = None;
        if self.items.is_empty() {
            ui.label(RichText::new("The dropzone is empty. Press Ctrl+` to park the card at the cursor here.").weak());
        }
        for it in self.items.iter().rev() {
            ui.horizontal(|ui| {
                ui.label(RichText::new(badge(it.kind)).monospace().small().strong());
                if ui.add(egui::Label::new(&it.label).truncate().sense(egui::Sense::click())).on_hover_text(format!("{}\nClick to insert at the cursor", it.label)).clicked() {
                    insert = Some(it.paras.clone());
                }
                if ui.small_button("Preview").clicked() {
                    preview = Some(it.id);
                }
                if ui.small_button("×").on_hover_text("Remove").clicked() {
                    remove = Some(it.id);
                }
            });
        }
        if !self.items.is_empty() && ui.small_button("Clear").clicked() {
            self.items.clear();
        }
        if let Some(id) = remove {
            self.items.retain(|i| i.id != id);
        }
        if let Some(id) = preview {
            self.open_preview(id);
        }
        insert
    }

    fn open_preview(&mut self, id: u64) {
        let Some(it) = self.items.iter().find(|i| i.id == id) else { return };
        let mut e = Editor::new(Doc::new(it.paras.clone()), egui::Id::new(("dz-preview", id)));
        e.read_mode = self.preview_read_mode;
        e.read_only = true;
        e.request_focus = false;
        self.preview = Some((id, e));
    }

    /// The full-size read-only preview, with Read mode, Copy and Close.
    /// Returns a clipboard to set when Copy was pressed.
    pub fn preview_ui(&mut self, ctx: &egui::Context, display: &Display) -> Option<RichClipboard> {
        let (id, _) = self.preview.as_ref()?;
        let title = self.items.iter().find(|i| i.id == *id).map(|i| i.label.clone()).unwrap_or_default();
        let mut open = true;
        let mut copy = None;
        let mut close = false;
        let mut read = self.preview_read_mode;
        egui::Window::new(format!("Preview: {}", title.chars().take(60).collect::<String>())).open(&mut open).default_size([720.0, 520.0]).show(ctx, |ui| {
            ui.horizontal(|ui| {
                ui.toggle_value(&mut read, "Read mode");
                if ui.button("Copy to clipboard").clicked() {
                    let e = &self.preview.as_ref().unwrap().1;
                    let text = e.doc.paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n");
                    copy = Some(RichClipboard { text, paras: e.doc.paras.clone(), html: None, threads: Vec::new() });
                }
                if ui.button("Close").clicked() || ui.input(|i| i.key_pressed(egui::Key::Escape)) {
                    close = true;
                }
            });
            ui.separator();
            let e = &mut self.preview.as_mut().unwrap().1;
            e.read_mode = read;
            // Read-only: the preview never edits the parked item.
            let mut scratch = RichClipboard::default();
            e.ui(ui, display, &mut scratch);
            e.read_mode = read;
        });
        self.preview_read_mode = read;
        if close || !open {
            self.preview = None;
        }
        copy
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn pieces_and_labels() {
        let paras = vec![
            Para::text_para(Kind::Block, "B1"),
            Para::text_para(Kind::Tag, "T1"),
            Para::text_para(Kind::Normal, "body"),
            Para::text_para(Kind::Block, "B2"),
            Para::text_para(Kind::Tag, "T2"),
        ];
        let p = split_pieces(&paras);
        assert_eq!(p.len(), 2, "a block keeps its cards; two blocks come apart");
        assert_eq!(label_for(&p[0]), ("B1".into(), "block"));
        let cards = split_pieces(&paras[1..3]);
        assert_eq!(cards.len(), 1);
        assert_eq!(label_for(&cards[0]).1, "card");
        assert_eq!(badge("card"), "CRD");
    }
}
