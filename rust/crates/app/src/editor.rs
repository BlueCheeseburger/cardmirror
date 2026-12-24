//! The editor widget: renders a [`Doc`] paragraph by paragraph, and turns
//! keyboard and mouse input into edits.
//!
//! Layout is cached per paragraph (keyed by the paragraph's revision,
//! the wrap width and the display config), and only paragraphs inside the
//! viewport are painted, so large files stay responsive.

use std::sync::Arc;
use std::time::{Duration, Instant};

use cardmirror_core::tablegrid::{Cell, Grid};
use cardmirror_core::{Doc, Evidence, Kind, Marks, Para, Pos, Selection};
use eframe::egui::{
    self, text::CCursor, Event, EventFilter, Galley, Id, Key, Modifiers, Pos2, Rect, Sense, Stroke, Ui, Vec2,
};

pub mod find;
pub mod markers;
pub mod pick;
pub mod pictures;
pub mod sections;
mod tables;

use crate::display::Display;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CondenseMode {
    Default,
    Spaces,
    Pilcrows,
    Uncondense,
    ToggleCase,
    Warning,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ShrinkMode {
    Cycle,
    Smart,
    Regrow,
}

/// What the last check found about a linked copy's source.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ZoneStatus {
    pub diverged: bool,
    pub missing: bool,
}

/// The desktop settings the editor follows, handed in by the app each frame.
#[derive(Clone, Debug, Default)]
pub struct EditorOpts {
    pub steady_caret: bool,
    pub drag_whole_words: bool,
    pub drag_rearrange: bool,
    /// Page flips slide (off with Reduce motion or its Reading view setting).
    pub reader_motion: bool,
    /// What Enter at the end of a Pocket, Hat, Block, Tag, Analytic or
    /// Undertag starts ("normal" or a style).
    pub enter_after: [String; 6],
    pub enter_analytic: bool,
    pub paste_cursor_tag: bool,
    pub cite_preview: bool,
    /// `findCategoryOrder`: heading, tag, analytic, undertag, cite, other.
    pub find_order: Vec<String>,
    /// `smartPasteConversion`: Word / web HTML becomes structure.
    pub smart_paste: bool,
    /// `insertHeadingsAfterSection`: inserts snap forward only.
    pub insert_after_section: bool,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum ZoneAction {
    Refresh(u32),
    Detach(u32),
    OpenSource(u32),
    CheckUpdates(u32),
    RePick(u32),
    Delete(u32),
}


/// After Undo or Redo: a paragraph that was on screen just before, the same in
/// every way, keeps its revision, and with it its layout. Every other one gets
/// a new revision, so nothing remembered about it is trusted.
fn touch_changed(paras: &mut [Para], before: &[Para]) {
    let was: std::collections::HashMap<u64, &Para> = before.iter().map(|p| (p.rev, p)).collect();
    for p in paras {
        if was.get(&p.rev) != Some(&&*p) {
            p.touch();
        }
    }
}

#[derive(Clone)]
struct Snapshot {
    paras: Vec<Para>,
    threads: Vec<cardmirror_core::Thread>,
    zones: Vec<cardmirror_core::Zone>,
    sel: Selection,
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum EditKind {
    Typing,
    Deleting,
    Other,
}

/// What the picture's right-click menu can ask for.
#[derive(Clone, Copy, Debug, PartialEq)]
pub enum ImageAct {
    EditAlt,
    Replace,
    AltAi,
    TableAi,
}

/// One cell of a table drawn in the page.
struct TCell {
    r: usize,
    c: usize,
    /// Relative to the table's top left.
    rect: Rect,
    galley: Arc<Galley>,
    cell: Arc<Cell>,
}

/// A table laid out as a grid (cells keep their merges).
struct TblLayout {
    cells: Vec<TCell>,
    height: f32,
    /// Where each column starts, and the last one's end.
    lefts: Vec<f32>,
    /// The page's width: the most the table takes.
    room: f32,
}

/// The cell being typed in, in the page.
#[derive(Clone)]
struct CellEdit {
    para: usize,
    r: usize,
    c: usize,
    text: String,
    /// The selection in the cell, in chars of its text.
    sel: (usize, usize),
    /// Formatting chosen with nothing selected, for what is typed next.
    marks: Option<Marks>,
    focus: bool,
    /// Where on screen the click that opened it was.
    click: Option<Pos2>,
    /// A drag selecting its text, from where to where.
    drag: Option<(Pos2, Pos2)>,
}

impl CellEdit {
    fn new(para: usize, r: usize, c: usize, g: &Grid) -> CellEdit {
        CellEdit { para, r, c, text: g.text[r][c].clone(), sel: (usize::MAX, usize::MAX), marks: None, focus: true, click: None, drag: None }
    }
}

/// The space between a cell's border and its text (`0.2rem 0.4rem`).
fn cell_pad(display: &Display) -> Vec2 {
    Vec2::new(6.4, 3.2) * display.zoom
}

/// A cell's text laid out in `w`, each paragraph aligned its own way.
fn cell_galley(ui: &Ui, display: &Display, cell: &Cell, w: f32) -> Arc<Galley> {
    let mut g = ui.fonts(|f| crate::display::lay_out(display.cell_job(cell, w), &|j| f.layout_job(j)));
    if cell.paras.iter().all(|p| matches!(p.align.as_deref(), None | Some("left" | "start" | "justify"))) {
        return g;
    }
    let out = Arc::make_mut(&mut g);
    let (mut at, mut k, mut end) = (0usize, 0usize, cell.paras[0].len());
    for row in &mut out.rows {
        while at > end && k + 1 < cell.paras.len() {
            k += 1;
            end += cell.paras[k].len() + 1;
        }
        at += row.char_count_including_newline();
        let free = (w - row.rect().width()).max(0.0);
        row.pos.x += match cell.paras[k].align.as_deref() {
            Some("center") => free / 2.0,
            Some("right" | "end") => free,
            _ => 0.0,
        };
    }
    out.rect.max.x = w;
    out.mesh_bounds.max.x = w;
    g
}

fn build_table_layout(ui: &Ui, display: &Display, g: &Grid, w: f32) -> TblLayout {
    let pad = cell_pad(display);
    let (rows, cols) = (g.rows(), g.cols().max(1));
    // The file's column widths, shrunk to fit the page; even ones without any.
    let mut widths: Vec<f32> = (0..cols).map(|c| g.widths.get(c).copied().unwrap_or(0) as f32 * display.zoom).collect();
    if widths.iter().all(|x| *x <= 0.0) {
        widths.fill(w / cols as f32);
    }
    widths.iter_mut().filter(|x| **x <= 0.0).for_each(|x| *x = 100.0 * display.zoom);
    let total: f32 = widths.iter().sum();
    let mut lefts = vec![0.0f32];
    for x in &widths {
        lefts.push(lefts[lefts.len() - 1] + x * (w / total).min(1.0));
    }
    let one_line = display.px(display.body_pt) * 1.3 + 2.0 * pad.y;
    let mut row_h = vec![one_line; rows];
    let mut cells = Vec::new();
    let mut tall: Vec<(usize, usize, f32)> = Vec::new();
    for (r, c, cell) in g.each() {
        let (cs, rs) = g.spans[r][c];
        let (cs, rs) = ((cs as usize).min(cols - c).max(1), (rs as usize).min(rows - r).max(1));
        let galley = cell_galley(ui, display, &cell, (lefts[c + cs] - lefts[c] - 2.0 * pad.x).max(20.0));
        let need = galley.size().y + 2.0 * pad.y;
        if rs == 1 {
            row_h[r] = row_h[r].max(need);
        } else {
            tall.push((r, rs, need));
        }
        cells.push((r, c, cs, rs, galley, cell));
    }
    for (r, rs, need) in tall {
        let have: f32 = row_h[r..r + rs].iter().sum();
        if need > have {
            row_h[r + rs - 1] += need - have;
        }
    }
    let mut tops = vec![0.0f32; rows + 1];
    for r in 0..rows {
        tops[r + 1] = tops[r] + row_h[r];
    }
    let cells = cells
        .into_iter()
        .map(|(r, c, cs, rs, galley, cell)| TCell { r, c, rect: Rect::from_min_max(Pos2::new(lefts[c], tops[r]), Pos2::new(lefts[c + cs], tops[r + rs])), galley, cell })
        .collect();
    TblLayout { cells, height: tops[rows], lefts, room: w }
}

struct Layout {
    /// The notes counted before it, when it has any of its own.
    notes: (u32, u32),
    rev: u64,
    key: u64,
    /// Card number drawn before the text, if any.
    number: Option<String>,
    /// Chars the number prefix adds before the paragraph's own text.
    prefix: usize,
    /// First paragraph of a linked copy (has the header above it).
    zone_start: bool,
    /// Char ranges drawn red as unread after a reading marker.
    unread: Vec<(usize, usize)>,
    /// Extra left indent from the card numbering indent options.
    ind: f32,
    /// The width the text wraps at, whether the number is bold, and where the
    /// paragraph sits: what `galley_job` needs besides the paragraph.
    w: f32,
    number_bold: bool,
    place: crate::display::Place,
    /// The space above it that its neighbor and style ask for (`above` is 0
    /// where read mode hides the paragraph).
    gap: f32,
    /// The laid-out text, only for paragraphs near the view (`trim_galleys`):
    /// it takes over 100 bytes a letter, so a long document's would fill
    /// memory. `Editor::galley` lays it out again when something needs it.
    galley: std::sync::OnceLock<Arc<Galley>>,
    /// What is kept of it: its size, its alignment and each row's height.
    size: Vec2,
    halign: egui::Align,
    rows: Box<[f32]>,
    /// Space above the text.
    above: f32,
    /// Total height including `above` and decoration padding.
    height: f32,
}

/// Rich clipboard shared between tabs: the plain text we put on the system
/// clipboard, and the paragraphs it came from. Pasting text that still
/// matches restores the formatting.
/// Selected text let go of by a drag.
pub struct TextDrop {
    pub clip: RichClipboard,
    pub copy: bool,
    pub pointer: Pos2,
}

#[derive(Default, Clone)]
pub struct RichClipboard {
    pub text: String,
    pub paras: Vec<Para>,
    /// The clipboard HTML of a text selection (open at both ends, so a
    /// paste merges in). None = whole paragraphs, built when published.
    pub html: Option<String>,
    /// The comment threads the copied text is anchored to, so they come
    /// along into another document.
    pub threads: Vec<cardmirror_core::Thread>,
}

/// A shadow selection (`similar-selection-plugin.ts`): ranges the format
/// commands act on together while the real selection is a bare cursor.
#[derive(Default, Clone, Debug)]
pub struct Shadow {
    pub matches: Vec<(Pos, Pos)>,
    /// Select Similar on a selection: matching stays inside it.
    pub scope: Option<(Pos, Pos)>,
    /// Waiting for a click inside the scope to pick the sample.
    pub awaiting: bool,
    /// Built with Ctrl/Cmd clicks: drawn like a normal selection.
    pub selection_look: bool,
    /// The range a Ctrl/Cmd drag would add, shown while dragging.
    pub pending: Option<(Pos, Pos)>,
    /// The selection the shadow last saw (a change re-checks it).
    seen: Option<Selection>,
}

impl Shadow {
    pub fn is_active(&self) -> bool {
        !self.matches.is_empty() || self.scope.is_some() || self.awaiting
    }
}

/// The space between two paragraphs. Margins collapse, as in CSS, except at a
/// card's edge: a card keeps its own margins inside it (`contain: layout`).
fn para_gap(display: &Display, above: &Para, p: &Para, was: crate::display::Place, is: crate::display::Place) -> f32 {
    let (below, over) = (display.space_below(above.kind), display.space_above(p.kind));
    let head = |p: &Para| matches!(p.kind, Kind::Tag | Kind::Analytic);
    let left = (was != crate::display::Place::Loose || head(above)) && is == crate::display::Place::Loose;
    if head(p) || left { below + over } else { below.max(over) }
}

/// The open footnote or endnote (`footnote-popover.ts`).
#[derive(Clone, Debug)]
pub struct OpenNote {
    pub pos: Pos,
    pub endnote: bool,
    pub text: String,
    /// Being changed, not only read.
    pub editing: bool,
    /// Where its number is on screen, once drawn.
    pub at: Option<Rect>,
    pub fresh: bool,
}

/// A pending Add Hyperlink: the trimmed selection and what to prefill.
#[derive(Clone, Debug)]
pub struct LinkRequest {
    /// Only the address of a link that is there (Edit Link…).
    pub edit: bool,
    pub from: Pos,
    pub to: Pos,
    pub text: String,
    pub href: String,
}

/// Repair Paragraph Integrity's state (`RepairParagraphState`).
#[derive(Clone, Debug, Default)]
pub struct Repair {
    /// The card, by its heading id.
    pub head_id: String,
    pub query: String,
    /// (para, from, to) occurrences of the query in the card's body.
    pub matches: Vec<(usize, usize, usize)>,
    /// Paragraphs to indent on exit.
    pub designated: Vec<usize>,
    /// This session's actions, newest last: (split at para, designated).
    actions: Vec<(Option<usize>, bool)>,
    pub hint: String,
}

/// Auto-Scroll's running state (`RunningState` in `auto-scroll.ts`).
#[derive(Clone, Debug)]
pub struct AutoScroll {
    velocity: f32,
    pos: Option<f32>,
    last_sample: f64,
    /// The speed card's adjustment on top of the measured pace.
    pub factor: f64,
    /// The speed card was used: stop following the blue bar.
    pub released: bool,
    /// Following the blue bar (chosen when it started).
    follow: bool,
    reader: cardmirror_core::readtime::Reader,
    lay: bool,
    /// Reading view: when to turn the page.
    page_due: Option<f64>,
}

impl AutoScroll {
    /// The pace the card shows, in words per minute.
    pub fn wpm(&self) -> i64 {
        (self.base_wpm() * self.factor).round() as i64
    }
    fn base_wpm(&self) -> f64 {
        match self.reader.lay_wpm {
            Some(l) if self.lay && l > 0.0 => l,
            _ if self.reader.wpm > 0.0 => self.reader.wpm,
            _ => 200.0,
        }
    }
    pub fn following(&self) -> bool {
        self.follow && !self.released
    }
}

const REPAIR_HINT: &str = "Narrow to one match, then Enter to break before it — Ctrl-Enter also indents it. Esc to exit.";

pub struct Editor {
    pub doc: Doc,
    pub sel: Selection,
    undo: Vec<Snapshot>,
    redo: Vec<Snapshot>,
    last_edit: Option<(EditKind, Instant)>,
    layouts: Vec<Option<Layout>>,
    /// The display settings the layouts were made with, and the context whose
    /// fonts lay out more.
    lay_with: Option<(u64, Arc<Display>, egui::Context)>,
    /// Read mode flows a card's body paragraphs into one: for each paragraph in
    /// such a group, the paragraph that owns the galley and where this one's text
    /// starts in it.
    fused: Vec<Option<(usize, usize)>>,
    /// For each owning paragraph, its group's paragraphs with their start chars.
    fuse_groups: std::collections::HashMap<usize, Vec<(usize, usize)>>,
    /// Paragraph tops (prefix sums of heights), rebuilt each frame.
    tops: Vec<f32>,
    /// Footnotes / endnotes before each paragraph (for numbering).
    notes_before: Vec<(u32, u32)>,
    /// Note being edited: (position, endnote, text).
    pub open_note: Option<OpenNote>,
    goal_x: Option<f32>,
    /// Marks the next typed text gets (after Ctrl+B with no selection etc.).
    typing_marks: Option<Marks>,
    /// The author of the cite right-clicked, for "Search Cards by \u{2026}".
    cite_hit: Option<String>,
    /// The right-clicked link: paragraph, start, end and address.
    link_hit: Option<(usize, usize, usize, String)>,
    /// A search for the app to open in Search Everything.
    pub search_request: Option<String>,
    /// Marks are drawn as pills, so the caret treats each as one piece.
    pills: bool,
    pub scroll_to_cursor: bool,
    /// Scroll so this paragraph sits at the top.
    pub scroll_to_para: Option<usize>,
    /// Scroll this far through the document: 0 is the top, 1 the bottom.
    pub scroll_frac: Option<f32>,
    /// The Find bar's matches (`find`).
    pub find: find::Find,
    num_indent: Vec<f32>,
    /// Select Similar Formatting's shadow selection.
    pub shadow: Shadow,
    /// This document's flashcards, as resolved (tinted in the text).
    pub learn_ranges: Vec<(Pos, Pos)>,
    /// `changes` when the live views were last made to match their sources.
    live_synced: u64,
    /// Tables drawn as grids, by paragraph revision.
    tbl_layouts: std::collections::HashMap<u64, Arc<TblLayout>>,
    /// The table cell being edited in the page.
    cell_edit: Option<CellEdit>,
    /// Cells selected together (`tables`), the cell a drag began in and where
    /// (None: from its text box), and a column border being dragged.
    cell_sel: Option<tables::CellSel>,
    cell_drag: Option<(usize, usize, usize)>,
    cell_drag_from: Option<Pos2>,
    col_drag: Option<tables::ColDrag>,
    /// Edits take no undo snapshot (see `in_cell`).
    quiet: bool,
    /// Highlighted text of tables by paragraph revision (read mode's flow).
    table_read: std::collections::HashMap<u64, String>,
    /// Highlighted text of the tables flowed into a card, by paragraph.
    fuse_tables: std::collections::HashMap<usize, String>,
    /// Private notes' anchors, tinted green.
    pub note_ranges: Vec<(Pos, Pos)>,
    /// Where this document's AI questions are anchored (a purple wash).
    pub ai_thread_ranges: Vec<(Pos, Pos)>,
    /// Text an AI call is working on, tinted purple (`ai-working-plugin`).
    pub ai_ranges: Vec<(Pos, Pos)>,
    /// A refused edit inside that text: flashed amber until this time (egui seconds).
    pub ai_flash: Vec<(Pos, Pos)>,
    pub ai_flash_until: f64,
    /// What partners' AI calls hold in a shared document, with their tags.
    pub partner_leases: Vec<(Pos, Pos, String)>,
    ai_none: Vec<(Pos, Pos)>,
    /// Bumped when a collaborator's or another window's document replaces this one.
    pub remote_gen: u64,
    /// Your own Shrink protections (Settings → Editing).
    pub shrink_rules: Vec<(String, bool)>,
    /// A format command is running once per shadow range: ranges are used
    /// as they are (no trailing-space trim) and edits keep the shadow.
    on_shadow: bool,
    /// Partners' carets and selections in a shared session.
    pub remote_cursors: Vec<RemoteCaret>,
    /// The partner (their id and name) whose caret the view keeps in sight.
    pub follow: Option<(String, String)>,
    /// Scrolling here just stopped following this partner.
    pub follow_stopped: Option<String>,
    pub read_mode: bool,
    /// Paged Reading view (session-only, per document).
    pub reader_view: bool,
    /// Current page in the Reading view.
    pub reader_page: usize,
    reader_wheel: f32,
    reader_last_flip: f64,
    /// The page shown (fractional mid-flip) when the last flip began, and when.
    reader_slide: (f32, f64),
    /// Rows placed by the last Reading view layout: (para, row, column, y).
    reader_rows: Vec<(usize, usize, usize, f32)>,
    reader_pages: usize,
    /// Columns per Reading view page.
    reader_cols: usize,
    pub dirty: bool,
    /// A span is open in hover select, or picked in hat mode: it is drawn by
    /// the mode, not as a selection.
    pub picking: bool,
    /// Hover select has a span open: a click does nothing, a drag selects.
    pub pick_open: bool,
    /// A drag began with a span open.
    pub pick_dragged: bool,
    /// The precision key is down: this drag takes letters, not words.
    pub drag_exact: bool,
    /// The paragraphs hat mode is labelling, in order.
    pub hat_paras: Vec<usize>,
    /// Room under the text for the key bar.
    pub runway: f32,
    /// A place to keep where it is on screen, and where that is.
    still: Option<(Pos, f32)>,
    pub id: Id,
    /// Paragraph index at the top of the viewport (for the outline).
    pub top_para: usize,
    /// Downfile's markers, in its window's documents.
    pub markers: Option<Box<markers::Markers>>,
    /// The room they take above each paragraph, and below the last.
    marker_room: Vec<f32>,
    last_click: Option<(Instant, Pos, u8)>,
    text_left: f32,
    wrap: f32,
    viewport_h: f32,
    pub request_focus: bool,
    pub show_comments: bool,
    last_paste_event: f64,
    /// Condense settings, set by the app.
    pub paragraph_integrity: bool,
    /// Condense's heading handling for a selection (Settings → Editing).
    pub heading_mode: cardmirror_core::condense::HeadingMode,
    pub use_pilcrows: bool,
    /// Condense with warning's two marker lines, whole.
    pub warning_pause: String,
    pub warning_resume: String,
    /// Typing-aid settings, set by the app.
    pub autocorrect: cardmirror_core::autocorrect::Config,
    /// Last typing-aid fix: (para, from, inserted chars, text to restore).
    ac_undo: Option<(usize, usize, usize, String)>,
    /// A notice from a key command for the status bar.
    pub last_message: Option<&'static str>,
    /// Color pens, set by the app: None is the "no color" pen (strips).
    pub highlight_pen: Option<String>,
    pub shading_pen: Option<String>,
    /// Copy Previous Cite takes only the nearest cite.
    pub cite_nearest_only: bool,
    /// What Unhighlight Card removed, with the undo depth right after it;
    /// dropped once that unhighlight leaves the undo history.
    hl_stash: Vec<(cardmirror_core::colors::HighlightStash, usize)>,
    /// Bridge formatting across the gaps at a format command's edges.
    pub gap_bridge: bool,
    /// F9 on underlined text also clears direct formatting (Verbatim's
    /// "F9 twice"; Settings → Editing).
    pub f9_clears: bool,
    /// "Highlight underlined text only" (Settings → Editing).
    pub underlined_only: bool,
    /// A paint stroke just ended: a drag or a double/triple-click select,
    /// not started with Shift. The flag: the strip key (Alt, or Control on a
    /// Mac) was held at release. The app paints it when the brush is armed.
    pub paint_stroke: Option<bool>,
    drag_shift: bool,
    /// Dragging selected text: its copy (the selection itself is left alone).
    text_drag: Option<RichClipboard>,
    /// Where each picture in view was drawn, on the screen.
    pics: Vec<(Pos, Rect)>,
    resizing: Option<pictures::Resizing>,
    /// A text drag that just ended: what was dragged, whether Ctrl/Cmd asked
    /// for a copy, and where the pointer was. The app drops it wherever that is.
    pub drop_out: Option<TextDrop>,
    /// Picked up from the page with Cmd/Ctrl+Option/Alt+Shift: its heading, for the app to drag.
    pub unit_out: Option<usize>,
    /// What such a press would take, and whether one is down.
    pickup_at: Option<std::ops::Range<usize>>,
    pickup_press: bool,
    /// Where this editor was drawn, and in which frame (to find a drop's target).
    pub drawn: Option<(Rect, u64)>,
    draw_origin: Pos2,
    /// A Ctrl/Cmd drag adding to the selection: (start, click count, the
    /// ranges it adds to).
    disc_drag: Option<(Pos, u8, Vec<(Pos, Pos)>)>,
    /// Settings → Editing → Acronym marking.
    pub acronyms: Vec<cardmirror_core::named::AcronymPattern>,
    pub gap_class: cardmirror_core::cleanup::GapClass,
    /// Extract Undertag wraps the excerpt in quotes.
    pub undertag_quotes: bool,
    /// Ctrl+K on text with no link: the app asks for the text and address.
    pub link_request: Option<LinkRequest>,
    /// The picture right-clicked (paragraph, char offset): the menu's target.
    pub image_hit: Option<Pos>,
    /// What the picture menu asked for; the app takes it.
    pub image_request: Option<(ImageAct, Pos)>,
    /// Repair Paragraph Integrity, while its bar is open.
    pub repair: Option<Repair>,
    /// The spellchecker, while spellcheck is on (shared by every tab).
    pub spell: Option<Arc<std::sync::Mutex<cardmirror_core::spell::Speller>>>,
    pub spell_skip_names: bool,
    /// Misspellings per paragraph: (rev, dictionary generation, skip names, ranges).
    spell_cache: Vec<Option<(u64, u64, bool, Vec<(usize, usize)>)>>,
    /// The flagged word under the last right-click: (para, from, to, word, suggestions).
    spell_hit: Option<(usize, usize, usize, String, Vec<String>)>,
    /// Words added to the dictionary, for the app to save.
    pub spell_added: Vec<String>,
    /// Read times in lay speed for this document (clicking the readout).
    pub lay: bool,
    /// The app applied the default speed to this document already.
    pub lay_initialized: bool,
    /// "Marked at 2:15" while the speech clock runs, set by the app.
    pub marker_label: Option<String>,
    /// Per-paragraph read counts (rev, counts) and the table built from them.
    /// A galley that stays in egui's cache while its font atlas lives: when it
    /// is replaced (egui rebuilds the atlas on a theme change, a scale change
    /// or when it nears full) every galley we hold is stale, so `font_epoch`
    /// bumps and layouts are redone.
    font_probe: Option<std::sync::Arc<egui::Galley>>,
    font_epoch: u64,
    read_cache: std::cell::RefCell<(u64, Vec<(u64, cardmirror_core::readtime::ReadCounts)>, std::rc::Rc<cardmirror_core::readtime::CountTable>)>,
    container_cache: std::cell::RefCell<Option<(u64, Pos, Pos, cardmirror_core::readtime::ReadCounts)>>,
    /// The line being read: a third of the way down the window.
    pub reading_pos: Pos,
    /// The reading-position marker: (seconds into the doc's read time,
    /// reader, lay), set by the app while the speech clock has started.
    pub pace: Option<(f64, cardmirror_core::readtime::Reader, bool)>,
    /// Where the pace bar is drawn (content y), gliding toward its target.
    pace_shown_y: Option<f32>,
    /// The pace bar's target position, for Auto-Scroll to follow.
    pub pace_pos: Option<(Pos, bool)>,
    /// Auto-Scroll, while it runs.
    pub auto_scroll: Option<AutoScroll>,
    /// A view that never edits (the dropzone preview).
    pub read_only: bool,
    /// Scroll offset seen last frame.
    last_scroll_top: f32,
    /// How far to scroll next frame (a drag held near an edge).
    pub nudge: f32,
    /// Linked-copy status from the last source check, by zone id.
    pub zone_status: std::collections::HashMap<u32, ZoneStatus>,
    /// A linked-copy header button the app should act on.
    pub zone_action: Option<ZoneAction>,
    pub opts: EditorOpts,
    /// Where a drag-select began, and how far from it it has gone (whole-word drags).
    drag_from: Option<(Pos, usize)>,
    /// The linked copy whose menu is open, and where (content coordinates).
    zone_menu: Option<(u32, Pos2)>,
    /// Bumped on every edit (and undo/redo): autosave and recovery compare it.
    pub changes: u64,
    /// Decoded pictures, keyed by the image's allocation (the Arc is kept
    /// alive in the value so the key stays unique). `None` = can't decode.
    textures: std::collections::HashMap<usize, (Arc<cardmirror_core::Image>, Option<egui::TextureHandle>)>,
}

const MERGE_WINDOW: Duration = Duration::from_millis(1200);
const MAX_UNDO: usize = 500;

/// A character Condense neither adds nor removes.
fn solid(c: char) -> bool {
    !c.is_whitespace() && c != '\u{00B6}'
}

/// How many of them come before `p`.
fn solid_before(doc: &Doc, p: Pos) -> usize {
    let n = |k: usize, upto: usize| doc.paras[k].runs.iter().flat_map(|r| r.text.chars()).take(upto).filter(|c| solid(*c)).count();
    (0..p.para).map(|k| n(k, usize::MAX)).sum::<usize>() + n(p.para, p.offset)
}

/// The place after the `n`th of them (before the next one with `start`).
fn at_solid(doc: &Doc, mut n: usize, start: bool) -> Pos {
    if n == 0 && !start {
        return doc.start();
    }
    for k in 0..doc.paras.len() {
        for (o, c) in doc.paras[k].runs.iter().flat_map(|r| r.text.chars()).enumerate() {
            if solid(c) {
                if n == 0 {
                    return Pos::new(k, o);
                }
                n -= 1;
                if n == 0 && !start {
                    return Pos::new(k, o + 1);
                }
            }
        }
    }
    doc.end()
}

impl Editor {
    pub fn new(doc: Doc, id: Id) -> Self {
        Editor {
            doc,
            sel: Selection::default(),
            undo: Vec::new(),
            redo: Vec::new(),
            last_edit: None,
            layouts: Vec::new(),
            lay_with: None,
            fused: Vec::new(),
            fuse_groups: std::collections::HashMap::new(),
            tops: Vec::new(),
            notes_before: Vec::new(),
            open_note: None,
            link_hit: None,
            goal_x: None,
            typing_marks: None,
            pills: false,
            cite_hit: None,
            search_request: None,
            scroll_to_cursor: false,
            scroll_to_para: None,
            scroll_frac: None,
            find: find::Find::default(),
            num_indent: Vec::new(),
            shadow: Shadow::default(),
            learn_ranges: Vec::new(),
            live_synced: u64::MAX,
            tbl_layouts: std::collections::HashMap::new(),
            cell_edit: None,
            cell_sel: None,
            cell_drag: None,
            cell_drag_from: None,
            col_drag: None,
            quiet: false,
            table_read: std::collections::HashMap::new(),
            fuse_tables: std::collections::HashMap::new(),
            note_ranges: Vec::new(),
            ai_thread_ranges: Vec::new(),
            ai_ranges: Vec::new(),
            ai_flash: Vec::new(),
            ai_flash_until: 0.0,
            partner_leases: Vec::new(),
            ai_none: Vec::new(),
            remote_gen: 0,
            shrink_rules: Vec::new(),
            heading_mode: Default::default(),
            on_shadow: false,
            remote_cursors: Vec::new(),
            follow: None,
            follow_stopped: None,
            read_mode: false,
            reader_view: false,
            reader_page: 0,
            reader_wheel: 0.0,
            reader_last_flip: 0.0,
            reader_slide: (0.0, 0.0),
            reader_rows: Vec::new(),
            reader_pages: 1,
            reader_cols: 1,
            dirty: false,
            id,
            top_para: 0,
            markers: None,
            marker_room: Vec::new(),
            last_click: None,
            text_left: 0.0,
            wrap: 600.0,
            viewport_h: 600.0,
            request_focus: true,
            show_comments: true,
            last_paste_event: -10.0,
            paragraph_integrity: true,
            use_pilcrows: true,
            warning_pause: "[PARAGRAPH INTEGRITY PAUSES]".into(),
            warning_resume: "[PARAGRAPH INTEGRITY RESUMES]".into(),
            last_message: None,
            highlight_pen: Some("yellow".into()),
            shading_pen: Some(cardmirror_core::colors::LOCKED_GRAY.into()),
            cite_nearest_only: true,
            hl_stash: Vec::new(),
            gap_bridge: true,
            f9_clears: true,
            underlined_only: false,
            paint_stroke: None,
            drag_shift: false,
            text_drag: None,
            pics: Vec::new(),
            resizing: None,
            drop_out: None,
            unit_out: None,
            pickup_at: None,
            pickup_press: false,
            drawn: None,
            draw_origin: Pos2::ZERO,
            disc_drag: None,
            acronyms: Vec::new(),
            gap_class: cardmirror_core::cleanup::GapClass::Both,
            undertag_quotes: false,
            link_request: None,
            image_hit: None,
            image_request: None,
            repair: None,
            spell: None,
            spell_skip_names: true,
            spell_cache: Vec::new(),
            spell_hit: None,
            spell_added: Vec::new(),
            lay: false,
            lay_initialized: false,
            marker_label: None,
            font_probe: None,
            font_epoch: 0,
            read_cache: std::cell::RefCell::new((u64::MAX, Vec::new(), Default::default())),
            container_cache: std::cell::RefCell::new(None),
            reading_pos: Pos::new(0, 0),
            pace: None,
            pace_shown_y: None,
            pace_pos: None,
            auto_scroll: None,
            read_only: false,
            last_scroll_top: 0.0,
            nudge: 0.0,
            autocorrect: Default::default(),
            ac_undo: None,
            zone_status: Default::default(),
            zone_action: None,
            opts: EditorOpts::default(),
            drag_from: None,
            zone_menu: None,
            changes: 0,
            picking: false,
            pick_open: false,
            pick_dragged: false,
            drag_exact: false,
            hat_paras: Vec::new(),
            runway: 0.0,
            still: None,
            textures: std::collections::HashMap::new(),
        }
    }

    /// Editing is off in read mode and in the Reading view (markers excepted).
    pub fn locked(&self) -> bool {
        self.read_mode || self.reader_view || self.read_only || self.in_live_view()
    }

    /// The selection lies inside live views: they mirror their source and are
    /// not edited through (edit the section they show instead).
    fn in_live_view(&self) -> bool {
        let live = |i: usize| self.doc.paras.get(i).and_then(|p| p.zone).and_then(|z| self.doc.zone(z)).is_some_and(|z| z.live_view);
        !self.doc.zones.is_empty() && live(self.sel.head.para) && live(self.sel.anchor.para)
    }

    /// Make every live view of this document equal to its source (run when the
    /// document changed). No Undo step: the content is derived.
    pub fn sync_live_views(&mut self) {
        if self.live_synced == self.changes {
            return;
        }
        self.live_synced = self.changes;
        let ids: Vec<u32> = self.doc.zones.iter().filter(|z| z.live_view && z.in_doc()).map(|z| z.id).collect();
        for id in ids {
            let Some((old, new_len)) = self.doc.sync_live_view(id) else { continue };
            // Positions after the view move with it; ones inside it stay inside.
            let shift = |p: Pos| -> Pos {
                if p.para >= old.end {
                    Pos::new((p.para + new_len).saturating_sub(old.len()), p.offset)
                } else if p.para >= old.start && p.para >= old.start + new_len {
                    Pos::new(old.start + new_len.saturating_sub(1), 0)
                } else {
                    p
                }
            };
            self.sel = Selection { anchor: shift(self.sel.anchor), head: shift(self.sel.head) };
            self.sel = Selection { anchor: self.doc.clamp(self.sel.anchor), head: self.doc.clamp(self.sel.head) };
        }
    }

    /// Ctrl+Shift+D: the reading-position marker. Allowed while locked.
    fn marker_text(&self) -> String {
        self.marker_label.clone().unwrap_or_else(|| format!("Marked {}", chrono::Local::now().format("%-I:%M")))
    }

    /// Mark Card (Ctrl+Alt+D): a marker at the end of each card the
    /// selection touches, or remove them when all are marked. Works in read mode.
    pub fn mark_card(&mut self) -> Option<&'static str> {
        let heads = cardmirror_core::colors::cards_for_selection(&self.doc, self.sel.from(), self.sel.to());
        let label = self.marker_text();
        let mut d = self.doc.clone();
        if !d.mark_cards(&heads, &label) {
            return Some("Put the cursor in a card to mark it");
        }
        self.checkpoint(EditKind::Other);
        self.doc = d;
        self.sel.anchor = self.doc.clamp(self.sel.anchor);
        self.sel.head = self.doc.clamp(self.sel.head);
        None
    }

    /// Star or unstar a heading in the outline (not a pocket).
    pub fn toggle_star(&mut self, para: usize) {
        let Some(p) = self.doc.paras.get(para) else { return };
        if !p.kind.is_heading() || p.kind == Kind::Pocket {
            return;
        }
        self.checkpoint(EditKind::Other);
        let p = &mut self.doc.paras[para];
        p.starred = !p.starred;
        p.touch();
    }

    // ---------- read times ----------

    fn doc_key(&self) -> u64 {
        self.doc.paras.iter().fold(self.doc.paras.len() as u64, |h, p| h.wrapping_mul(31).wrapping_add(p.rev))
    }

    /// The per-paragraph count table, rebuilt only for changed paragraphs.
    pub fn read_table(&self) -> std::rc::Rc<cardmirror_core::readtime::CountTable> {
        use cardmirror_core::readtime::{para_counts, CountTable};
        let key = self.doc_key();
        let mut c = self.read_cache.borrow_mut();
        if c.0 != key {
            let old = std::mem::take(&mut c.1);
            let mut by_rev: std::collections::HashMap<u64, cardmirror_core::readtime::ReadCounts> = old.into_iter().collect();
            let per: Vec<(u64, cardmirror_core::readtime::ReadCounts)> =
                self.doc.paras.iter().map(|p| (p.rev, by_rev.remove(&p.rev).unwrap_or_else(|| para_counts(p)))).collect();
            c.2 = std::rc::Rc::new(CountTable::from_counts(per.iter().map(|x| x.1).collect()));
            c.1 = per;
            c.0 = key;
        }
        c.2.clone()
    }

    /// The selection's counts, if there is one.
    pub fn selection_counts(&self) -> Option<cardmirror_core::readtime::ReadCounts> {
        (!self.sel.is_empty()).then(|| cardmirror_core::readtime::range_counts(&self.doc, self.sel.from(), self.sel.to()))
    }

    /// The card / analytic / block section around the cursor and its counts.
    pub fn container_counts(&self) -> Option<(&'static str, cardmirror_core::readtime::ReadCounts)> {
        let (label, a, b) = cardmirror_core::readtime::enclosing_container(&self.doc, self.sel.head)?;
        let key = self.doc_key();
        let mut c = self.container_cache.borrow_mut();
        if let Some((k, ca, cb, counts)) = *c {
            if (k, ca, cb) == (key, a, b) {
                return Some((label, counts));
            }
        }
        let counts = cardmirror_core::readtime::range_counts(&self.doc, a, b);
        *c = Some((key, a, b, counts));
        Some((label, counts))
    }

    /// What's left from the reading line (or the selection's end).
    pub fn remaining_counts(&self) -> cardmirror_core::readtime::ReadCounts {
        let at = if self.reader_view || self.tops.is_empty() { self.sel.to() } else { self.reading_pos };
        self.read_table().remaining(&self.doc, at)
    }

    // ---------- Auto-Scroll ----------

    /// Start Auto-Scroll at `reader`'s pace (following the blue bar when
    /// `follow`). False when there's nothing left to scroll or turn.
    pub fn start_auto_scroll(&mut self, reader: cardmirror_core::readtime::Reader, lay: bool, follow: bool) -> bool {
        if self.auto_scroll.is_some() {
            return false;
        }
        if self.reader_view {
            if self.reader_pages < 2 || self.reader_page >= self.reader_pages - 1 {
                return false;
            }
        } else {
            let total = *self.tops.last().unwrap_or(&0.0) + 200.0;
            let max_top = total - self.viewport_h;
            if max_top < 2.0 || self.last_scroll_top >= max_top - 1.0 {
                return false;
            }
        }
        self.auto_scroll = Some(AutoScroll { velocity: 60.0, pos: None, last_sample: f64::MIN, factor: 1.0, released: false, follow, reader, lay, page_due: None });
        true
    }

    pub fn stop_auto_scroll(&mut self) {
        self.auto_scroll = None;
    }

    /// The speed card's ◀ / ▶ (`adjustAutoScrollSpeed`): this run only, and
    /// it lets go of the blue bar.
    pub fn adjust_auto_scroll(&mut self, delta: i64) {
        if let Some(a) = self.auto_scroll.as_mut() {
            let base = a.base_wpm();
            let shown = (base * a.factor).round() as i64;
            a.factor = (shown + delta).clamp(30, 1000) as f64 / base;
            a.released = true;
            a.last_sample = f64::MIN;
            a.page_due = None;
        }
    }

    /// Seconds to read the paragraph rows on the current Reading view page.
    fn page_read_seconds(&self, reader: &cardmirror_core::readtime::Reader, lay: bool) -> f64 {
        let count = self.reader_cols.max(1);
        let mut c = cardmirror_core::readtime::ReadCounts::default();
        for &(i, r, col, _) in &self.reader_rows {
            if col / count != self.reader_page {
                continue;
            }
            let Some(l) = self.layouts.get(i).and_then(|l| l.as_ref()) else { continue };
            let g = self.galley(i);
            let Some(row) = g.rows.get(r) else { continue };
            let start: usize = g.rows[..r].iter().map(|x| x.char_count_including_newline()).sum();
            let end = start + row.char_count_including_newline();
            let pre = l.prefix;
            let (a, b) = (start.saturating_sub(pre), end.saturating_sub(pre));
            c = c.add(cardmirror_core::readtime::para_range_counts(&self.doc.paras[i], a, b));
        }
        cardmirror_core::readtime::read_seconds(c, reader, lay).unwrap_or(0.0)
    }

    /// One Reading view tick: follow the bar's page, or turn after the page's read time.
    fn auto_scroll_pages(&mut self, now: f64, ctx: &egui::Context) {
        let Some(a) = self.auto_scroll.clone() else { return };
        if a.following() {
            if let Some((p, at_end)) = self.pace_pos {
                let count = self.reader_cols.max(1);
                if let Some(r) = self.reader_rows.iter().find(|r| r.0 >= p.para) {
                    self.reader_page = r.2 / count;
                }
                if at_end {
                    self.auto_scroll = None;
                    return;
                }
                ctx.request_repaint_after(Duration::from_millis(300));
                return;
            }
        }
        match a.page_due {
            None => {
                let secs = self.page_read_seconds(&a.reader, a.lay) / a.factor;
                self.auto_scroll.as_mut().unwrap().page_due = Some(now + secs);
                ctx.request_repaint_after(Duration::from_secs_f64(secs.max(0.05)));
            }
            Some(due) if now >= due => {
                if self.reader_page + 1 >= self.reader_pages {
                    self.auto_scroll = None;
                    return;
                }
                self.reader_page += 1;
                self.auto_scroll.as_mut().unwrap().page_due = None;
                ctx.request_repaint_after(Duration::from_millis(300));
            }
            Some(due) => ctx.request_repaint_after(Duration::from_secs_f64((due - now).max(0.01))),
        }
    }

    /// The next scroll offset while Auto-Scroll runs in the scrolling view.
    /// Where to scroll so the followed partner's caret is mid-view, when it
    /// has left the middle half (`followTick`). Scrolling by hand, Esc and the
    /// scrolling keys stop it (`onFollowEscape`).
    fn follow_offset(&mut self, ui: &Ui, display: &Display) -> Option<f32> {
        let (peer, name) = self.follow.clone()?;
        let view = ui.available_rect_before_wrap();
        let stop = ui.input(|i| {
            let over = i.pointer.hover_pos().is_some_and(|p| view.contains(p));
            let on_bar = i.pointer.primary_pressed() && i.pointer.interact_pos().is_some_and(|p| view.contains(p) && p.x > view.right() - 12.0);
            let key = i.events.iter().any(|e| {
                matches!(e, Event::Key { key: Key::Escape | Key::PageUp | Key::PageDown, pressed: true, .. })
                    || matches!(e, Event::Key { key: Key::Home | Key::End, pressed: true, modifiers, .. } if modifiers.command)
            });
            (over && i.raw_scroll_delta.y != 0.0) || on_bar || key
        });
        if stop {
            self.follow = None;
            self.follow_stopped = Some(name);
            return None;
        }
        let head = self.doc.clamp(self.remote_cursors.iter().find(|c| c.peer == peer)?.head);
        let (y, h, top) = (self.cursor_rect(head, display), view.height(), self.last_scroll_top);
        let seen = y.top() >= top + h * 0.25 && y.bottom() <= top + h * 0.75;
        (!seen).then(|| y.center().y - h / 2.0)
    }

    fn auto_scroll_offset(&mut self, ui: &Ui, display: &Display, total_h: f32) -> Option<f32> {
        let a = self.auto_scroll.clone()?;
        let vh = self.viewport_h;
        let now = ui.input(|i| i.time);
        let dt = ui.input(|i| i.stable_dt).min(0.1);
        if a.following() {
            if let Some((p, at_end)) = self.pace_pos {
                let y = self.pace_shown_y.unwrap_or_else(|| self.cursor_rect(p, display).center().y);
                // `scrollTopForReadingLine`, the inverse of the reading line.
                let rel = y - 6.0;
                let third = vh / 3.0;
                let to = if rel <= 0.0 { 0.0 } else if rel < 2.0 * third { rel / 2.0 } else { rel - third };
                if at_end {
                    self.auto_scroll = None;
                }
                return Some(to);
            }
        }
        let st = self.last_scroll_top;
        let mut a2 = a.clone();
        if now - a.last_sample >= 0.3 {
            // Sample the read-aloud time of the 220 px under the reading line.
            let top = st + 1.0 + (vh / 3.0).min(st);
            let bot = (top + 220.0).min(st + vh - 1.0);
            a2.velocity = if bot <= top {
                60.0
            } else {
                let x = self.text_left + self.wrap / 2.0;
                let (p1, p2) = (self.pos_from_point(Pos2::new(x, top), display), self.pos_from_point(Pos2::new(x, bot), display));
                let c = cardmirror_core::readtime::range_counts(&self.doc, p1.min(p2), p1.max(p2));
                match cardmirror_core::readtime::read_seconds(c, &a.reader, a.lay) {
                    None => 60.0,
                    Some(s) if s <= 0.0 => 900.0,
                    Some(s) => ((bot - top) / s as f32).clamp(3.0, 900.0),
                }
            };
            a2.last_sample = now;
        }
        let mut pos = a.pos.unwrap_or(st);
        if (st - pos).abs() > 1.5 {
            pos = st;
        }
        pos += a2.velocity * a.factor as f32 * dt;
        a2.pos = Some(pos);
        if pos >= total_h - vh - 1.0 {
            self.auto_scroll = None;
            return Some(pos);
        }
        self.auto_scroll = Some(a2);
        Some(pos)
    }

    pub fn toggle_reading_marker(&mut self) {
        if self.read_only {
            return;
        }
        self.checkpoint(EditKind::Other);
        let label = self.marker_text();
        let p = self.doc.toggle_reading_marker(self.sel.head, &label);
        self.sel = Selection::caret(p);
        self.typing_marks = None;
        self.scroll_to_cursor = true;
    }

    // ---------- history ----------

    fn checkpoint(&mut self, kind: EditKind) {
        // A cell's own paragraphs stand in for the document: `in_cell` takes
        // the snapshot.
        if self.quiet {
            return;
        }
        let now = Instant::now();
        let merge = matches!(self.last_edit, Some((k, t)) if k == kind && kind != EditKind::Other && now - t < MERGE_WINDOW);
        if !merge {
            self.undo.push(Snapshot { paras: self.doc.paras.clone(), threads: self.doc.threads.clone(), zones: self.doc.zones.clone(), sel: self.sel });
            if self.undo.len() > MAX_UNDO {
                self.undo.remove(0);
            }
        }
        self.redo.clear();
        self.last_edit = Some((kind, now));
        self.dirty = true;
        self.changes += 1;
        if !self.on_shadow {
            self.shadow = Shadow::default();
        }
    }

    pub fn undo(&mut self) {
        if let Some(s) = self.undo.pop() {
            let threads = std::mem::replace(&mut self.doc.threads, s.threads);
            let zones = std::mem::replace(&mut self.doc.zones, s.zones);
            self.redo.push(Snapshot { paras: std::mem::replace(&mut self.doc.paras, s.paras), threads, zones, sel: self.sel });
            self.sel = s.sel;
            // An undone unhighlight can't be rehighlighted any more, even
            // after later edits bring the history back to that depth.
            let depth = self.undo.len();
            self.hl_stash.retain(|(_, d)| *d <= depth);
            let before = self.redo.last().map(|s| &s.paras[..]).unwrap_or_default();
            touch_changed(&mut self.doc.paras, before);
            self.after_history();
        }
    }

    /// Something to redo.
    pub fn can_redo(&self) -> bool {
        !self.redo.is_empty()
    }

    pub fn redo(&mut self) {
        if let Some(s) = self.redo.pop() {
            let threads = std::mem::replace(&mut self.doc.threads, s.threads);
            let zones = std::mem::replace(&mut self.doc.zones, s.zones);
            self.undo.push(Snapshot { paras: std::mem::replace(&mut self.doc.paras, s.paras), threads, zones, sel: self.sel });
            self.sel = s.sel;
            let before = self.undo.last().map(|s| &s.paras[..]).unwrap_or_default();
            touch_changed(&mut self.doc.paras, before);
            self.after_history();
        }
    }

    fn after_history(&mut self) {
        self.sel.anchor = self.doc.clamp(self.sel.anchor);
        self.sel.head = self.doc.clamp(self.sel.head);
        self.last_edit = None;
        self.dirty = true;
        self.changes += 1;
        self.scroll_to_cursor = true;
    }

    // ---------- edit commands (also used by the ribbon) ----------

    /// The selection as typing replaces it: one that ends at the start of a
    /// paragraph leaves the line break before it, unless that is all it has.
    fn typed_over(&self) -> (Pos, Pos) {
        let (a, b) = (self.sel.from(), self.sel.to());
        if a.para < b.para && b.offset == 0 {
            let end = Pos::new(b.para - 1, self.doc.paras[b.para - 1].len());
            if a < end {
                return (a, end);
            }
        }
        (a, b)
    }

    /// The selection out, for what replaces it.
    fn delete_selection(&mut self) -> Pos {
        let p = self.doc.delete_joined(self.sel.from(), self.sel.to());
        self.sel = Selection::caret(p);
        p
    }

    /// The selection out for good (Backspace, Delete, Cut): whole paragraphs
    /// go with their line breaks.
    fn remove_selection(&mut self) {
        let p = self.doc.delete_selected(self.sel.from(), self.sel.to());
        self.sel = Selection::caret(p);
    }

    pub fn insert_text(&mut self, text: &str) {
        if self.locked() || text.is_empty() {
            return;
        }
        self.checkpoint(if text.contains('\n') { EditKind::Other } else { EditKind::Typing });
        let (a, b) = self.typed_over();
        let was = self.typing_marks.take();
        let (at, marks) = if a < b {
            let marks = was.unwrap_or_else(|| self.doc.marks_over(a, b));
            (self.doc.delete_joined(a, b), marks)
        } else {
            (a, was.unwrap_or_else(|| self.doc.paras[a.para].marks_at(a.offset)))
        };
        let end = self.doc.insert_text(at, text, &marks);
        self.sel = Selection::caret(end);
        self.typing_marks = None;
        self.moved();
    }

    pub fn enter(&mut self, soft: bool) {
        if self.locked() {
            return;
        }
        if soft {
            self.insert_text("\u{2028}");
            return;
        }
        self.checkpoint(EditKind::Other);
        if !self.sel.is_empty() {
            let (a, b) = self.typed_over();
            let at = self.doc.delete_joined(a, b);
            self.sel = Selection::caret(self.doc.split_replaced(at));
            self.moved();
            return;
        }
        let at = self.sel.head;
        let at_end = at.offset == self.doc.paras[at.para].len();
        let kind = self.doc.paras[at.para].kind;
        let in_card = self.in_card_text(at.para);
        let p = self.doc.split_para(at);
        self.sel = Selection::caret(p);
        // `enterAfter*` / `enterAlwaysAnalytic`: the new line starts in a style,
        // as if that style's key were pressed on it (one undo reverts both).
        if at_end {
            let slot = match kind {
                Kind::Pocket => Some(0),
                Kind::Hat => Some(1),
                Kind::Block => Some(2),
                Kind::Tag => Some(3),
                Kind::Analytic => Some(4),
                Kind::Undertag => Some(5),
                _ => None,
            };
            let picked = slot.map(|k| self.opts.enter_after[k].as_str()).filter(|v| *v != "normal" && !v.is_empty());
            let style = match picked {
                Some("pocket") => Some(Kind::Pocket),
                Some("hat") => Some(Kind::Hat),
                Some("block") => Some(Kind::Block),
                Some("tag") => Some(Kind::Tag),
                Some("analytic") => Some(Kind::Analytic),
                Some("undertag") => Some(Kind::Undertag),
                _ if self.opts.enter_analytic && !in_card && matches!(kind, Kind::Normal | Kind::Analytic | Kind::Pocket | Kind::Hat | Kind::Block | Kind::Tag) => Some(Kind::Analytic),
                _ => None,
            };
            if let Some(k) = style {
                self.doc.set_kind(p, p, k);
            }
        }
        self.moved();
    }

    /// How many characters lie between two positions (paragraph breaks count one).
    fn char_dist(&self, a: Pos, b: Pos) -> usize {
        let (a, b) = if (a.para, a.offset) <= (b.para, b.offset) { (a, b) } else { (b, a) };
        if a.para == b.para {
            return b.offset - a.offset;
        }
        let mid: usize = ((a.para + 1)..b.para).map(|k| self.doc.paras[k].len() + 1).sum();
        self.doc.paras[a.para].len() - a.offset + 1 + mid + b.offset
    }

    /// Paragraph `i` is card text: a body, cite or undertag line under a tag.
    fn in_card_text(&self, i: usize) -> bool {
        if !matches!(self.doc.paras[i].kind, Kind::Normal | Kind::Undertag | Kind::Raw) {
            return false;
        }
        let mut k = i;
        while k > 0 && matches!(self.doc.paras[k].kind, Kind::Normal | Kind::Undertag | Kind::Raw) {
            k -= 1;
        }
        self.doc.paras[k].kind == Kind::Tag
    }

    pub fn backspace(&mut self, word: bool) {
        let h = self.sel.head;
        self.erase(if word { self.doc.word_left(h) } else { self.prev_pos(h) });
    }

    pub fn delete_forward(&mut self, word: bool) {
        let h = self.sel.head;
        self.erase(if word { self.doc.word_right(h) } else { self.next_pos(h) });
    }

    /// The selection, or what lies between the caret and `to`.
    fn erase(&mut self, to: Pos) {
        if self.locked() {
            return;
        }
        let h = self.sel.head;
        if !self.sel.is_empty() {
            self.checkpoint(EditKind::Deleting);
            self.remove_selection();
        } else if to.para == h.para {
            if to == h {
                return;
            }
            self.checkpoint(EditKind::Deleting);
            self.sel = Selection::caret(self.doc.delete(h, to));
        } else {
            // Across a paragraph break: some joins would break up a card.
            let mut d = self.doc.clone();
            let Some(p) = (if to < h { d.join_back(h.para) } else { d.join_forward(h.para) }) else { return };
            self.checkpoint(EditKind::Deleting);
            self.doc = d;
            self.sel = Selection::caret(p);
        }
        self.moved();
    }

    pub fn select_all(&mut self) {
        self.sel = Selection { anchor: self.doc.start(), head: self.doc.end() };
    }

    pub fn selected_text(&self) -> String {
        self.doc.text_in(self.sel.from(), self.sel.to())
    }

    /// Another document in this one's place, with nothing to undo (scripted runs).
    pub fn start_over(&mut self, paras: Vec<Para>, anchor: (usize, usize), head: (usize, usize)) {
        self.doc.paras = paras;
        self.doc.ensure_nonempty();
        self.sel = Selection { anchor: self.doc.clamp(Pos::new(anchor.0, anchor.1)), head: self.doc.clamp(Pos::new(head.0, head.1)) };
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
        self.typing_marks = None;
        self.ac_undo = None;
        self.cell_edit = None;
        self.cell_sel = None;
        self.shadow = Shadow::default();
        self.request_focus = true;
        self.moved();
    }

    /// The selection as the desktop's clipboard HTML.
    pub fn selection_html(&self, display: &Display) -> String {
        cardmirror_core::clipboard_html::selection_html(&self.doc, self.sel.from(), self.sel.to(), &crate::clip::appearance(display))
    }

    // ---------- Select Similar Formatting (shadow selection) ----------

    /// Select Similar Formatting (`selectSimilar`). A bare cursor lights up
    /// every run formatted like the one at the cursor; a selection becomes
    /// the scope and the next click inside it picks the sample; running it
    /// again while waiting cancels. Returns a message to show.
    pub fn select_similar(&mut self, display: &Display) -> Option<&'static str> {
        if self.shadow.awaiting {
            self.shadow = Shadow::default();
            return None;
        }
        if self.sel.is_empty() {
            let pt = |k: Kind, m: &Marks| display.run_pt(k, m);
            let matches = cardmirror_core::similar::similar_matches(&self.doc, self.sel.head, None, &pt);
            if matches.is_empty() {
                return Some("Put the cursor in some text first.");
            }
            self.shadow = Shadow { matches, seen: Some(self.sel), ..Default::default() };
            return None;
        }
        let scope = (self.sel.from(), self.sel.to());
        self.sel = Selection::caret(scope.0);
        self.shadow = Shadow { scope: Some(scope), awaiting: true, seen: Some(self.sel), ..Default::default() };
        Some("Click in the highlighted area to select similar.")
    }

    /// Right-click on a ribbon style button (`selectAllOfStyle`): every
    /// instance of the style, inside a fresh selection or the scope already
    /// drawn (sticky), else the whole document. False when there is none.
    pub fn select_all_of_style(&mut self, sel: cardmirror_core::similar::StyleSel) -> bool {
        let scope = if self.sel.is_empty() { self.shadow.scope } else { Some((self.sel.from(), self.sel.to())) };
        let matches = cardmirror_core::similar::style_matches(&self.doc, sel, scope);
        if matches.is_empty() {
            return false;
        }
        if let Some(s) = scope {
            if !self.sel.is_empty() {
                self.sel = Selection::caret(s.0);
            }
        }
        self.shadow = Shadow { matches, scope, seen: Some(self.sel), ..Default::default() };
        true
    }

    /// After the selection moved (the plugin's selection branch): a click
    /// inside the waiting scope picks the sample; a click in a match keeps
    /// the shadow; a click elsewhere in the scope re-picks; anything else
    /// dismisses.
    fn shadow_follow_selection(&mut self, display: &Display) {
        if !self.shadow.is_active() || self.shadow.seen == Some(self.sel) {
            return;
        }
        self.shadow.seen = Some(self.sel);
        let sel = self.sel;
        let inside = |s: (Pos, Pos)| sel.from() >= s.0 && sel.to() <= s.1;
        let pt = |k: Kind, m: &Marks| display.run_pt(k, m);
        if self.shadow.awaiting {
            let Some(scope) = self.shadow.scope else { return };
            if !sel.is_empty() {
                return;
            }
            if !inside(scope) {
                self.shadow = Shadow::default();
                return;
            }
            self.shadow.matches = cardmirror_core::similar::similar_matches(&self.doc, sel.head, Some(scope), &pt);
            self.shadow.awaiting = false;
            return;
        }
        if self.shadow.matches.is_empty() {
            return;
        }
        if sel.is_empty() && self.shadow.matches.iter().any(|&(a, b)| sel.head >= a && sel.head <= b) {
            return;
        }
        if let Some(scope) = self.shadow.scope.filter(|&s| inside(s)) {
            if !sel.is_empty() {
                return;
            }
            let m = cardmirror_core::similar::similar_matches(&self.doc, sel.head, Some(scope), &pt);
            if !m.is_empty() {
                self.shadow.matches = m;
            }
            return;
        }
        self.shadow = Shadow::default();
    }

    /// Run a format command once on each shadow range, as one undo step,
    /// when the shadow is up and nothing is selected. False otherwise (the
    /// caller runs the command normally).
    /// In a table cell being typed in, run it there instead.
    pub fn run_on_shadow(&mut self, mut f: impl FnMut(&mut Editor)) -> bool {
        if self.cell_at_caret().is_some() {
            return self.in_cell(f);
        }
        if !self.sel.is_empty() || self.shadow.matches.is_empty() || self.locked() {
            return false;
        }
        let keep = self.sel;
        let depth = self.undo.len();
        self.on_shadow = true;
        let ranges = self.shadow.matches.clone();
        for &(a, b) in ranges.iter().rev() {
            self.sel = Selection { anchor: a, head: b };
            f(self);
        }
        self.on_shadow = false;
        // One undo step: keep the snapshot from before the first range.
        if self.undo.len() > depth + 1 {
            self.undo.truncate(depth + 1);
        }
        // Undo puts the caret back where it was, not on the last range run.
        if let Some(snap) = self.undo.get_mut(depth) {
            snap.sel = keep;
        }
        self.sel = keep;
        self.typing_marks = None;
        self.shadow.seen = Some(self.sel);
        true
    }

    /// A same-style re-press over a shadow (`bulkReapplyStructuralOnShadow`):
    /// each covered paragraph already of `kind` loses its indent and its
    /// direct size and font color. False when none is covered.
    pub fn reapply_on_shadow(&mut self, kind: Kind) -> bool {
        if !self.sel.is_empty() || self.shadow.matches.is_empty() || self.locked() {
            return false;
        }
        let mut paras: Vec<usize> = self.shadow.matches.iter().flat_map(|&(a, b)| a.para..=b.para).filter(|&i| self.doc.paras[i].kind == kind).collect();
        paras.dedup();
        if paras.is_empty() {
            return false;
        }
        self.on_shadow = true;
        self.checkpoint(EditKind::Other);
        self.on_shadow = false;
        for i in paras {
            let p = &mut self.doc.paras[i];
            p.indent = 0;
            for r in &mut p.runs {
                r.marks.size = None;
                r.marks.color = None;
            }
            p.normalize();
            p.touch();
        }
        true
    }

    /// The range a Ctrl/Cmd gesture adds (`discontinuousRangeFor`): a click
    /// adds the word, a triple-click the paragraph; a drag adds what it
    /// covered, snapped out to whole words after a double-click and to whole
    /// paragraphs after a triple-click.
    fn disc_range(&self, start: Pos, end: Option<Pos>, count: u8) -> (Pos, Pos) {
        let word = |p: Pos| self.doc.word_range(p).unwrap_or_else(|| self.doc.word_at(p));
        let para = |p: Pos| (Pos::new(p.para, 0), Pos::new(p.para, self.doc.paras[p.para].len()));
        let unit = |p: Pos| if count >= 3 { para(p) } else { word(p) };
        match end.filter(|e| *e != start) {
            None => unit(start),
            Some(e) => {
                let (lo, hi) = (start.min(e), start.max(e));
                if count >= 2 {
                    (unit(lo).0.min(lo), unit(hi).1.max(hi))
                } else {
                    (lo, hi)
                }
            }
        }
    }

    /// A Ctrl/Cmd click: a click on a word already picked takes its piece
    /// out (`selectedRangeIndexForUnit`); otherwise the word or paragraph
    /// is added.
    fn disc_click(&mut self, p: Pos, count: u8, mut base: Vec<(Pos, Pos)>) {
        if count == 1 {
            let (a, b) = self.disc_range(p, None, 1);
            let word: String = self.doc.text_in(a, b);
            let core_b = Pos::new(a.para, a.offset + word.trim_end().chars().count());
            if a.para == b.para && core_b > a {
                if let Some(i) = base.iter().position(|&(x, y)| x < core_b && y > a) {
                    base.remove(i);
                    self.set_pieces(base, Some(p));
                    return;
                }
            }
        }
        base.push(self.disc_range(p, None, count));
        self.set_pieces(base, None);
    }

    /// `setManualShadowSelection`: the pieces merged (empty ones dropped),
    /// the caret inside the first so the shadow stays up; none left clears
    /// it, the caret going to `caret_when_empty`.
    fn set_pieces(&mut self, mut ranges: Vec<(Pos, Pos)>, caret_when_empty: Option<Pos>) {
        ranges.retain(|(a, b)| b > a);
        ranges.sort();
        let mut merged: Vec<(Pos, Pos)> = Vec::new();
        for r in ranges {
            match merged.last_mut() {
                Some(last) if r.0 <= last.1 => last.1 = last.1.max(r.1),
                _ => merged.push(r),
            }
        }
        if merged.is_empty() {
            self.shadow = Shadow::default();
            if let Some(c) = caret_when_empty {
                self.sel = Selection::caret(c);
            }
            return;
        }
        self.sel = Selection::caret(merged[0].0);
        self.shadow = Shadow { matches: merged, selection_look: true, seen: Some(self.sel), ..Default::default() };
    }

    /// Copy with the shadow up and nothing selected: every match, in order
    /// (text one per line, HTML concatenated).
    fn shadow_copy(&self, display: &Display) -> RichClipboard {
        let m = &self.shadow.matches;
        let paras: Vec<Para> = m.iter().flat_map(|&(a, b)| self.doc.slice(a, b)).collect();
        let text = m.iter().map(|&(a, b)| self.doc.text_in(a, b)).collect::<Vec<_>>().join("\n");
        let html = cardmirror_core::clipboard_html::ranges_html(&self.doc, m, &crate::clip::appearance(display));
        RichClipboard { threads: self.threads_for(&paras), text, paras, html: Some(html) }
    }

    /// The threads `paras` carry comment anchors for.
    pub fn threads_for(&self, paras: &[Para]) -> Vec<cardmirror_core::Thread> {
        let mut ids: Vec<String> = Vec::new();
        paras.iter().for_each(|p| p.each_run(|r| ids.extend(r.marks.comments.iter().cloned())));
        self.doc.threads.iter().filter(|t| ids.contains(&t.id)).cloned().collect()
    }

    pub fn copy(&self) -> Option<RichClipboard> {
        if self.sel.is_empty() {
            return None;
        }
        let paras = self.doc.slice(self.sel.from(), self.sel.to());
        Some(RichClipboard { text: self.selected_text(), threads: self.threads_for(&paras), paras, html: None })
    }

    pub fn cut(&mut self) -> Option<RichClipboard> {
        let c = self.copy()?;
        if self.locked() {
            return Some(c);
        }
        self.checkpoint(EditKind::Other);
        self.remove_selection();
        self.moved();
        Some(c)
    }

    /// Paste. Uses the rich copy when the system clipboard still holds the
    /// text we put there.
    pub fn paste(&mut self, text: &str, rich: Option<&RichClipboard>) {
        if self.locked() {
            return;
        }
        match self.clipboard_paras(text, rich) {
            Some((paras, threads)) => self.paste_paras_with(paras, &threads),
            None if text.trim_matches(|c: char| c.is_whitespace() || c == cardmirror_core::model::IMAGE_CHAR).is_empty() && self.paste_picture() => {}
            None => self.paste_lines(text.replace("\r\n", "\n").split(['\n', '\r']).filter(|l| !l.is_empty())),
        }
    }

    /// Pasted text, a paragraph to a line, in the formatting around it.
    fn paste_lines<'a>(&mut self, lines: impl Iterator<Item = &'a str>) {
        let lines: Vec<&str> = lines.collect();
        if self.locked() || lines.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let at = self.clear_for_paste();
        let marks = self.doc.paras[at.para].marks_at(at.offset);
        let heading = self.doc.paras[at.para].kind.is_heading();
        let end = if let [one] = lines[..] {
            self.doc.insert_text(at, one, &marks)
        } else {
            // Under a heading the rest is plain card text.
            let paras: Vec<Para> = lines.iter().enumerate().map(|(k, l)| Para::new(Kind::Normal, vec![cardmirror_core::Run::new(*l, if heading && k > 0 { Marks::default() } else { marks.clone() })])).collect();
            self.doc.insert_pasted(at, &paras)
        };
        self.sel = Selection::caret(end);
        self.moved();
    }

    /// The selection out, for a paste. Returns where that goes.
    fn clear_for_paste(&mut self) -> Pos {
        let (a, b) = self.typed_over();
        self.typing_marks = None;
        if a < b { self.doc.delete_joined(a, b) } else { a }
    }

    /// The formatted paragraphs being pasted, with their comment threads: our
    /// own copy while the clipboard still holds its text, else another app's
    /// HTML (Word, web pages). None: plain text only.
    fn clipboard_paras(&self, text: &str, rich: Option<&RichClipboard>) -> Option<(Vec<Para>, Vec<cardmirror_core::Thread>)> {
        let norm = |s: &str| s.replace("\r\n", "\n");
        if let Some(r) = rich.filter(|r| !r.paras.is_empty() && (norm(&r.text) == norm(text) || crate::testdrive::on() && text == "@own")) {
            return Some((r.paras.clone(), r.threads.clone()));
        }
        if crate::testdrive::on() {
            let html = crate::testdrive::take_html()?;
            return Some(cardmirror_core::html_paste::convert_with_threads(&html, self.opts.smart_paste)).filter(|(p, _)| !p.is_empty());
        }
        let html = arboard::Clipboard::new().ok().and_then(|mut c| c.get().html().ok()).filter(|h| !h.trim().is_empty())?;
        Some(cardmirror_core::html_paste::convert_with_threads(&html, self.opts.smart_paste)).filter(|(p, _)| !p.is_empty())
    }

    /// Typed text, through the typing aids (smart quotes, dashes, custom
    /// autocorrect, auto-capitalize, URL links).
    pub fn type_text(&mut self, t: &str) {
        let pending = self.ac_undo.take();
        if self.locked() || !self.sel.is_empty() {
            self.insert_text(t);
            return;
        }
        // Typing beside a pill is ordinary text, not more of the red mark.
        if let Some((a, b)) = self.mark_at(self.sel.head) {
            let h = &mut self.sel.head;
            if h.offset > a || h.offset == 0 {
                h.offset = if h.offset > a { b } else { a };
                self.sel.anchor = self.sel.head;
                let mut m = self.typing_marks.take().unwrap_or_else(|| self.doc.paras[self.sel.head.para].marks_at(self.sel.head.offset));
                if m.color.as_deref() == Some(cardmirror_core::edit::READING_MARKER_COLOR) {
                    m.color = None;
                }
                self.typing_marks = Some(m);
            }
        }
        let h = self.sel.head;
        let p = &self.doc.paras[h.para];
        let before: String = p.text().chars().take(h.offset).collect();
        let in_heading = matches!(p.kind, Kind::Tag | Kind::Analytic);
        drop(pending);
        if t == " " {
            self.autolink_before_cursor();
        }
        match cardmirror_core::autocorrect::on_type(&self.autocorrect, &before, t, in_heading) {
            Some(fix) => {
                self.checkpoint(EditKind::Other);
                let marks = self.typing_marks.take().unwrap_or_else(|| self.doc.paras[h.para].marks_at(h.offset));
                let from = Pos::new(h.para, fix.from);
                self.doc.delete(from, h);
                let end = self.doc.insert_text(from, &fix.insert, &marks);
                self.sel = Selection::caret(end);
                self.ac_undo = Some((h.para, fix.from, fix.insert.chars().count(), fix.revert));
                self.moved();
            }
            None => self.insert_text(t),
        }
    }

    /// Backspace right after a typing aid fired restores what was typed.
    fn revert_autocorrect(&mut self) -> bool {
        let Some((para, from, len, revert)) = self.ac_undo.take() else { return false };
        if !self.sel.is_empty() || self.sel.head != Pos::new(para, from + len) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        let marks = self.doc.paras[para].marks_at(from + 1);
        self.doc.delete(Pos::new(para, from), Pos::new(para, from + len));
        let end = self.doc.insert_text(Pos::new(para, from), &revert, &marks);
        self.sel = Selection::caret(end);
        self.moved();
        true
    }

    /// "Link URLs as you type": a URL just before the cursor gets a link.
    fn autolink_before_cursor(&mut self) {
        if !self.autocorrect.link_urls || !self.sel.is_empty() || self.locked() {
            return;
        }
        let h = self.sel.head;
        let before: String = self.doc.paras[h.para].text().chars().take(h.offset).collect();
        if let Some((a, b, href)) = cardmirror_core::autocorrect::url_before(&before) {
            let already = self.doc.all_marks(Pos::new(h.para, a), Pos::new(h.para, b), |m| m.link.is_some());
            if !already {
                self.checkpoint(EditKind::Other);
                self.doc.apply_marks(Pos::new(h.para, a), Pos::new(h.para, b), |m| m.link = Some(href.clone()));
            }
        }
    }

    /// Paste converted paragraphs (smart paste from Word or the web).
    /// Paste converted paragraphs with the comment threads they carry.
    pub fn paste_paras_with(&mut self, mut paras: Vec<Para>, threads: &[cardmirror_core::Thread]) {
        if self.locked() || paras.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let at = self.clear_for_paste();
        self.doc.adopt_pasted_threads(&mut paras, threads);
        let end = self.doc.insert_pasted(at, &paras);
        self.sel = Selection::caret(self.paste_landing(at, end, &paras));
        self.moved();
    }

    /// `pasteCursor`: after a whole card or heading pasted into a card body,
    /// the cursor can land at the end of the first pasted heading.
    fn paste_landing(&self, at: Pos, end: Pos, paras: &[Para]) -> Pos {
        if !self.opts.paste_cursor_tag {
            return end;
        }
        let Some(k) = paras.iter().position(|p| p.kind.outline_level().is_some()) else { return end };
        // Where that heading went: the paste begins at `at` (a new paragraph
        // when it starts with a heading pasted mid-text).
        let first = if at.offset == 0 || paras[0].kind.outline_level().is_none() { at.para } else { at.para + 1 };
        let i = (first + k).min(self.doc.paras.len() - 1);
        if self.doc.paras[i].kind.outline_level().is_some() { Pos::new(i, self.doc.paras[i].len()) } else { end }
    }

    pub fn paste_paras(&mut self, paras: &[Para]) {
        if self.locked() || paras.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let at = if self.sel.is_empty() { self.sel.head } else { self.delete_selection() };
        let end = self.doc.insert_slice(at, paras);
        self.sel = Selection::caret(end);
        self.moved();
    }

    /// Paste as plain text in the surrounding formatting (F2).
    pub fn paste_plain(&mut self, text: &str) {
        if self.locked() || text.is_empty() {
            return;
        }
        let from = &self.doc.paras[self.sel.from().para];
        let one_line = matches!(from.kind, Kind::Tag | Kind::Analytic | Kind::Undertag) || from.has_cite();
        let text = cardmirror_core::structure::plain_paste(text, one_line);
        if !text.is_empty() {
            self.paste_lines(text.split('\n'));
        }
    }

    /// The range a mark command acts on: the selection, or the word at the
    /// cursor when nothing is selected.
    fn target_range(&self) -> (Pos, Pos) {
        if self.sel.is_empty() {
            self.doc.word_at(self.sel.head)
        } else {
            (self.sel.from(), self.sel.to())
        }
    }

    /// Toggle a mark over the selection (or word). `has` tests for it, `set`
    /// turns it on or off.
    pub fn toggle_mark(&mut self, has: impl Fn(&Marks) -> bool, set: impl Fn(&mut Marks, bool)) {
        if self.locked() {
            return;
        }
        if self.sel.is_empty() {
            // No selection: affects what's typed next.
            let mut m = self.typing_marks.clone().unwrap_or_else(|| {
                let h = self.sel.head;
                self.doc.paras[h.para].marks_at(h.offset)
            });
            let on = !has(&m);
            set(&mut m, on);
            self.typing_marks = Some(m);
            return;
        }
        let (a, b) = self.fmt_range();
        let on = !self.doc.all_marks(a, b, &has);
        self.checkpoint(EditKind::Other);
        self.doc.apply_marks(a, b, |m| set(m, on));
    }

    /// Run a custom style: add its marks, or remove them where the selection
    /// already has all of them (`customStyleTransaction`). A caret changes
    /// what's typed next. False when the style sets nothing.
    pub fn apply_custom_style(&mut self, st: &cardmirror_core::custom_styles::CustomStyle) -> bool {
        if st.is_empty() {
            return false;
        }
        self.toggle_mark(|m| st.is_on(m), |m, on| st.set(m, on));
        true
    }

    /// The range a named-style command works on (`getOperatingRanges`):
    /// the selection less a trailing space, else the word at the cursor.
    fn op_range(&self) -> Option<(Pos, Pos)> {
        if self.sel.is_empty() {
            self.doc.word_range(self.sel.head)
        } else {
            Some(self.fmt_range())
        }
    }

    /// The selection a format command works on: less a trailing space,
    /// except a shadow range, which is used as it is.
    fn fmt_range(&self) -> (Pos, Pos) {
        if self.on_shadow {
            (self.sel.from(), self.sel.to())
        } else {
            self.doc.formatting_range(self.sel.from(), self.sel.to())
        }
    }

    /// F8 Cite / F9 Underline / F10 Emphasis, as the desktop app runs them
    /// (`named.rs`): Cite and Emphasis apply to body text (again re-applies;
    /// Ctrl+F10 removes emphasis), F9 toggles.
    pub fn toggle_evidence(&mut self, e: Evidence) {
        if self.locked() {
            return;
        }
        let Some((a, b)) = self.op_range() else { return };
        let mut d = self.doc.clone();
        let changed = match e {
            Evidence::Underline => d.apply_underline(a, b, self.f9_clears),
            ev => d.apply_body_mark(a, b, ev, None),
        };
        if changed {
            self.checkpoint(EditKind::Other);
            self.doc = d;
            self.bridge(a, b, true);
        }
    }

    // ---------- voice control (`voice/dispatch.ts`, `landing.ts`) ----------

    /// "bare": strip underline, emphasis and highlight from the selection.
    pub fn clear_pen_marks(&mut self) -> bool {
        if self.locked() || self.sel.is_empty() {
            return false;
        }
        let (a, b) = (self.sel.from(), self.sel.to());
        let pen = |m: &Marks| m.underline_direct || m.highlight.is_some() || matches!(m.evidence, Some(Evidence::Underline | Evidence::Emphasis));
        if !self.doc.any_marks(a, b, pen) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.doc.apply_marks(a, b, |m| {
            if matches!(m.evidence, Some(Evidence::Underline | Evidence::Emphasis)) {
                m.evidence = None;
            }
            m.underline_direct = false;
            m.highlight = None;
        });
        true
    }

    /// Arm a dictation pen: what's typed next carries the mark (`armPen`).
    pub fn arm_typing(&mut self, f: impl Fn(&mut Marks)) {
        let mut m = self.typing_marks.clone().unwrap_or_else(|| {
            let h = self.sel.head;
            self.doc.paras[h.para].marks_at(h.offset)
        });
        f(&mut m);
        self.typing_marks = Some(m);
    }

    /// "card": a fresh empty card after the one the cursor is in (or after
    /// the cursor's paragraph), cursor in its tag.
    pub fn insert_empty_card(&mut self) -> bool {
        if self.locked() {
            return false;
        }
        let at = self.sel.from().para;
        let mut start = None;
        for i in (0..=at).rev() {
            match self.doc.paras[i].kind {
                Kind::Tag | Kind::Analytic => {
                    start = Some(i);
                    break;
                }
                Kind::Normal | Kind::Undertag | Kind::Raw => {}
                _ => break,
            }
        }
        let insert = start.map_or(at + 1, |s| self.doc.card_range(s).end);
        self.checkpoint(EditKind::Other);
        self.doc.paras.insert(insert, Para::new(Kind::Tag, Vec::new()));
        self.sel = Selection::caret(Pos::new(insert, 0));
        self.typing_marks = None;
        self.moved();
        true
    }

    /// Up to `n` characters before the cursor, paragraphs joined by a
    /// newline (`textBetween(from - n, from, '\n')`).
    pub fn text_before_cursor(&self, n: usize) -> String {
        let h = self.sel.from();
        let mut out: Vec<char> = self.doc.paras[h.para].text().chars().take(h.offset).collect();
        let mut p = h.para;
        while out.len() < n && p > 0 {
            p -= 1;
            let mut prev: Vec<char> = self.doc.paras[p].text().chars().collect();
            prev.push('\n');
            prev.extend(out);
            out = prev;
        }
        out[out.len().saturating_sub(n)..].iter().collect()
    }

    /// Ctrl+U (`toggleUnderlineTyping`): like F9 on a selection; at a bare
    /// cursor it turns underline on or off for what's typed next.
    pub fn underline_typing(&mut self) {
        if self.locked() {
            return;
        }
        if !self.sel.is_empty() {
            self.toggle_evidence(Evidence::Underline);
            return;
        }
        let st = cardmirror_core::named::structural(self.doc.paras[self.sel.head.para].kind);
        self.toggle_mark(
            |m| m.underline_direct || matches!(m.evidence, Some(Evidence::Underline | Evidence::Emphasis)),
            |m, on| {
                if on {
                    if st {
                        m.underline_direct = true;
                    } else {
                        m.evidence = Some(Evidence::Underline);
                    }
                } else {
                    m.underline_direct = false;
                    if matches!(m.evidence, Some(Evidence::Underline | Evidence::Emphasis)) {
                        m.evidence = None;
                    }
                }
            },
        );
    }

    /// Go to Next / Previous Pocket, Hat, Block or Tag (`moveToHeadingOfType`):
    /// the start of the nearest heading of that kind past the cursor.
    pub fn go_to_heading(&mut self, kind: Kind, next: bool) -> bool {
        let caret = self.sel.head;
        let found = if next {
            (0..self.doc.paras.len()).find(|&i| self.doc.paras[i].kind == kind && Pos::new(i, 0) > caret)
        } else {
            (0..self.doc.paras.len()).rev().find(|&i| self.doc.paras[i].kind == kind && Pos::new(i, 0) < caret)
        };
        let Some(i) = found else { return false };
        self.sel = Selection::caret(Pos::new(i, 0));
        self.scroll_to_para = Some(i);
        self.goal_x = None;
        self.typing_marks = None;
        true
    }

    /// The cursor's card or heading section, ignoring any selection
    /// (`resolveCursorStructureRange`): [start, end) paragraphs.
    pub fn cursor_structure(&self) -> Option<(usize, usize)> {
        self.doc.container_at(self.sel.head.para).map(|(a, b, _)| (a, b))
    }

    /// Select Current Heading (Alt+A).
    pub fn select_current_heading(&mut self) -> bool {
        let Some((a, b)) = self.cursor_structure() else { return false };
        let last = b - 1;
        self.sel = Selection { anchor: Pos::new(a, 0), head: Pos::new(last, self.doc.paras[last].len()) };
        self.scroll_to_cursor = true;
        true
    }

    /// The cursor's structure as a clipboard (Copy Current Heading).
    pub fn current_heading_clip(&self) -> Option<RichClipboard> {
        let (a, b) = self.cursor_structure()?;
        let paras: Vec<Para> = self.doc.paras[a..b].to_vec();
        let text = paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n");
        Some(RichClipboard { threads: self.threads_for(&paras), text, paras, html: None })
    }

    /// Delete Current Heading: the whole card or section, no shell left.
    pub fn delete_current_heading(&mut self) -> bool {
        if self.locked() {
            return false;
        }
        let Some((a, b)) = self.cursor_structure() else { return false };
        if self.doc.paras[a..b].iter().any(|p| p.zone.is_some()) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.doc.paras.drain(a..b);
        if self.doc.paras.is_empty() {
            self.doc.paras.push(Para::text_para(Kind::Normal, ""));
        }
        // The start of what follows, else the end of what came before.
        self.sel = Selection::caret(if a < self.doc.paras.len() { Pos::new(a, 0) } else { self.doc.end() });
        self.moved();
        true
    }

    /// The sections headed by `starts`, outermost only, in document order.
    pub fn outer_sections(&self, starts: &[usize]) -> Vec<std::ops::Range<usize>> {
        let mut v: Vec<usize> = starts.iter().copied().filter(|s| *s < self.doc.paras.len() && self.doc.paras[*s].kind.outline_level().is_some()).collect();
        v.sort_unstable();
        v.dedup();
        let mut out: Vec<std::ops::Range<usize>> = Vec::new();
        for s in v {
            let r = self.doc.section_range(s);
            if out.last().is_some_and(|p| r.start < p.end) {
                continue;
            }
            out.push(r);
        }
        out
    }

    /// Copy Heading and Contents for the outline's selection, in document order.
    pub fn sections_clip(&self, starts: &[usize]) -> Option<RichClipboard> {
        let paras: Vec<Para> = self.outer_sections(starts).into_iter().flat_map(|r| self.doc.paras[r].to_vec()).collect();
        if paras.is_empty() {
            return None;
        }
        let text = paras.iter().map(|p| p.text()).collect::<Vec<_>>().join("\n");
        Some(RichClipboard { threads: self.threads_for(&paras), text, paras, html: None })
    }

    /// Delete Heading and Contents for the outline's selection (one undo step).
    /// Sections holding a linked copy are left alone, like Delete Current Heading.
    pub fn delete_sections(&mut self, starts: &[usize]) -> bool {
        if self.locked() {
            return false;
        }
        let ranges: Vec<_> = self.outer_sections(starts).into_iter().filter(|r| !self.doc.paras[r.clone()].iter().any(|p| p.zone.is_some())).collect();
        if ranges.is_empty() {
            return false;
        }
        self.checkpoint(EditKind::Other);
        for r in ranges.iter().rev() {
            self.doc.paras.drain(r.clone());
        }
        if self.doc.paras.is_empty() {
            self.doc.paras.push(Para::text_para(Kind::Normal, ""));
        }
        let at = ranges[0].start.min(self.doc.paras.len() - 1);
        self.sel = Selection::caret(Pos::new(at, 0));
        self.moved();
        true
    }

    /// Alphabetize the outline's selected sections.
    /// Convert Cards to Read Mode: the card at the cursor, or every card the
    /// selection touches, is rewritten to just what read mode shows.
    pub fn convert_cards_to_read_mode(&mut self, o: &cardmirror_core::readmode::ReadOpts) -> usize {
        if self.locked() {
            return 0;
        }
        let (a, b) = (self.sel.from().para, self.sel.to().para);
        let mut starts = Vec::new();
        for s in 0..self.doc.paras.len() {
            if self.doc.paras[s].kind != Kind::Tag {
                continue;
            }
            let r = self.doc.card_range(s);
            if (self.sel.anchor == self.sel.head && a >= r.start && a < r.end) || (self.sel.anchor != self.sel.head && r.start <= b && r.end > a) {
                starts.push(s);
            }
        }
        let mut d = self.doc.clone();
        let n = cardmirror_core::readmode::convert_cards(&mut d, &starts, o);
        if n == 0 {
            return 0;
        }
        self.checkpoint(EditKind::Other);
        self.doc.paras = d.paras;
        let c = self.doc.clamp(Pos::new(starts[0], 0));
        self.sel = Selection { anchor: c, head: c };
        self.moved();
        n
    }

    pub fn alphabetize_sections(&mut self, starts: &[usize]) -> bool {
        if self.locked() {
            return false;
        }
        let mut d = self.doc.clone();
        if !d.alphabetize_sections(starts) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.doc.paras = d.paras;
        self.moved();
        true
    }

    /// Move Container Up / Down (Ctrl+Alt+↑ / ↓): the card or section at the
    /// cursor moves one spot; the cursor stays in it so the key repeats.
    pub fn move_container(&mut self, up: bool) -> bool {
        if self.locked() {
            return false;
        }
        let para = self.sel.head.para;
        let Some((start, _, _)) = self.doc.container_at(para) else { return false };
        let mut d = self.doc.clone();
        let Some(at) = d.move_container(para, up) else { return false };
        self.checkpoint(EditKind::Other);
        self.doc = d;
        let delta = at as isize - start as isize;
        let mv = |p: Pos| Pos::new((p.para as isize + delta).max(0) as usize, p.offset);
        self.sel = Selection { anchor: self.doc.clamp(mv(self.sel.anchor)), head: self.doc.clamp(mv(self.sel.head)) };
        self.scroll_to_cursor = true;
        self.moved();
        true
    }

    /// Ctrl+F10: emphasis back to underline over the selection (no word at
    /// a bare cursor). False when nothing there is emphasized.
    pub fn remove_emphasis(&mut self) -> bool {
        if self.locked() || self.sel.is_empty() {
            return false;
        }
        let (a, b) = self.fmt_range();
        let mut d = self.doc.clone();
        if !d.remove_emphasis(a, b) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.doc = d;
        self.bridge(a, b, true);
        true
    }

    /// Emphasis + Background Color: F10, then the background pen over the
    /// same text (None = the "No background" pen).
    pub fn emphasis_and_shading(&mut self, pen: Option<&str>) {
        if self.locked() {
            return;
        }
        let Some((a, b)) = self.op_range() else { return };
        let mut d = self.doc.clone();
        if d.apply_body_mark(a, b, Evidence::Emphasis, Some(pen)) {
            self.checkpoint(EditKind::Other);
            self.doc = d;
            self.bridge(a, b, true);
        }
    }

    /// Alt+F10 / Underline Acronym / Alt+F11 on the selection. False when
    /// there's no selection or no letter to mark.
    pub fn acronym(&mut self, how: cardmirror_core::named::AcronymMark) -> bool {
        if self.locked() || self.sel.is_empty() {
            return false;
        }
        let (a, b) = (self.sel.from(), self.sel.to());
        let mut d = self.doc.clone();
        if !d.mark_acronym(a, b, &how, &self.acronyms) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.doc = d;
        true
    }

    /// The automatic gap bridge after a format command on `[a, b)`
    /// (`withGapFix`), over the range with its trailing space trimmed.
    fn bridge(&mut self, a: Pos, b: Pos, named: bool) {
        if !self.gap_bridge {
            return;
        }
        let (a, b) = cardmirror_core::colors::trim_trailing(&self.doc, a, b);
        if a < b {
            self.doc.bridge_gaps(&[(a, b)], named, self.gap_class, None);
        }
    }

    /// The same after a highlight or background: around each piece painted
    /// when only the underlined text was.
    fn bridge_paint(&mut self, a: Pos, b: Pos, pieces: Vec<(Pos, Pos)>) {
        if pieces.is_empty() {
            self.bridge(a, b, false);
        } else if self.gap_bridge {
            self.doc.bridge_painted(&pieces, self.gap_class);
        }
    }

    /// The same after a font size command: the space between two words takes
    /// their size too.
    fn bridge_sizes(&mut self, a: Pos, b: Pos, display: &Display) {
        if self.gap_bridge && a < b {
            let kind = self.doc.paras[a.para].kind;
            self.doc.bridge_gaps(&[(a, b)], false, self.gap_class, Some(&|m| display.run_pt(kind, m)));
        }
    }

    /// F11 / the Highlight button: repaint with `color`, or strip when the
    /// range already wears it. None is the "No highlight" pen: strip.
    pub fn toggle_highlight(&mut self, color: Option<&str>) -> bool {
        self.paint_toggle(false, color)
    }

    /// F11 / Ctrl+Shift+F11 on the selection (`applyHighlight` /
    /// `applyShading`, in `named.rs`). False with no selection (the app
    /// arms the paintbrush then) or nothing to do.
    pub fn paint_toggle(&mut self, shading: bool, color: Option<&str>) -> bool {
        if self.locked() || self.sel.is_empty() {
            return false;
        }
        let (a, b) = self.fmt_range();
        let mut d = self.doc.clone();
        let pieces = if self.underlined_only { d.underlined_pieces(a, b) } else { Vec::new() };
        if !d.apply_paint(a, b, shading, color, self.underlined_only) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.doc = d;
        self.bridge_paint(a, b, pieces);
        true
    }

    // ---------- citation and color tools ----------

    /// Alt+F8: Copy Previous Cite.
    pub fn copy_previous_cite(&mut self) -> Option<&'static str> {
        if self.locked() {
            return None;
        }
        let mut d = self.doc.clone();
        let Some(p) = d.copy_previous_cite(self.sel.from(), self.cite_nearest_only) else {
            return Some("No earlier cite to copy");
        };
        self.checkpoint(EditKind::Other);
        self.doc = d;
        self.sel = Selection::caret(p);
        self.moved();
        None
    }

    /// Alt+Shift+F8: Extract Card. The selection stays where it was.
    pub fn extract_card(&mut self) -> &'static str {
        if self.locked() {
            return "Extract Card doesn't work in read mode";
        }
        let mut d = self.doc.clone();
        match d.extract_card(self.sel.from(), self.sel.to()) {
            Some(at) => {
                let analytic = d.paras[at].kind == Kind::Analytic;
                self.checkpoint(EditKind::Other);
                self.doc = d;
                if analytic { "Extracted to a new analytic below." } else { "Extracted to a new card below." }
            }
            None => "Select body text inside one card to extract it",
        }
    }

    /// Copy All Cards With Matching Cite: the clipboard and a notice.
    pub fn matching_cite_cards(&self) -> Result<(RichClipboard, String), &'static str> {
        use cardmirror_core::cites;
        let q = cites::cite_query(&self.doc, self.sel.from(), self.sel.to())
            .ok_or("Put the cursor in a cite, or select part of one, to copy the cards that share it.")?;
        let paras = cites::cards_with_matching_cite(&self.doc, &q);
        let n = paras.iter().filter(|p| matches!(p.kind, Kind::Tag | Kind::Analytic)).count();
        if n == 0 {
            return Err("No card has a matching cite.");
        }
        let text = paras.iter().map(|p| if p.kind == Kind::Raw { p.raw_label.clone() } else { p.text() }).collect::<Vec<_>>().join("\n");
        let what = if q.whole { "with this cite" } else { "whose cite contains the selection" };
        Ok((RichClipboard { threads: self.threads_for(&paras), text, paras, html: None }, format!("Copied {n} card{} {what}.", if n == 1 { "" } else { "s" })))
    }

    /// Create Reference: the excerpt for the clipboard.
    pub fn create_reference(&self, o: &cardmirror_core::cites::RefOptions, display: &crate::display::Display) -> Option<RichClipboard> {
        let paras = cardmirror_core::cites::reference_paras(&self.doc, self.sel.from(), self.sel.to(), &|k, m| display.run_pt(k, m), o)?;
        Some(RichClipboard { text: cardmirror_core::cites::reference_plain(&paras), paras, html: None, threads: Vec::new() })
    }

    /// Run a document edit as one undo step if it changed anything.
    fn color_edit(&mut self, f: impl FnOnce(&mut Doc, Pos, Pos) -> bool) -> bool {
        if self.locked() {
            return false;
        }
        let mut d = self.doc.clone();
        if !f(&mut d, self.sel.from(), self.sel.to()) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.doc.paras = d.paras;
        true
    }

    pub fn lock_highlighting(&mut self) -> bool {
        self.color_edit(|d, a, b| d.lock_highlighting(a, b))
    }

    /// Standardize Highlighting / Background Color (document, or the
    /// selection), optionally sparing one color.
    pub fn standardize(&mut self, shading: bool, except: Option<&str>) -> bool {
        let pen = if shading { self.shading_pen.clone() } else { self.highlight_pen.clone() };
        self.color_edit(|d, a, b| if shading { d.standardize_shading(a, b, pen.as_deref(), except) } else { d.standardize_highlight(a, b, pen.as_deref(), except) })
    }

    /// Highlight ↔ Background over the selection, or the card at the
    /// cursor (as the Card menu runs it).
    pub fn convert_highlight(&mut self, to_shading: bool) -> bool {
        if self.sel.is_empty() {
            return false;
        }
        let (a, b) = self.fmt_range();
        self.color_edit(|d, _, _| {
            if to_shading { d.highlight_to_shading(a, b) } else { d.shading_to_highlight(a, b) }
        })
    }

    /// Flip Quote Direction: every curly quote in the selection to the
    /// opposite direction (`flipQuoteDirection`). Selection only.
    pub fn flip_quotes(&mut self) -> bool {
        if self.sel.is_empty() || self.locked() {
            return false;
        }
        self.color_edit(|d, a, b| {
            d.map_chars(a, b, |c| match c {
                '\u{2018}' => Some('\u{2019}'),
                '\u{2019}' => Some('\u{2018}'),
                '\u{201C}' => Some('\u{201D}'),
                '\u{201D}' => Some('\u{201C}'),
                _ => None,
            })
        })
    }

    /// Insert an empty `rows` x `cols` table after the cursor's paragraph
    /// (in place of it when that is an empty body paragraph). Returns its index.
    pub fn insert_table(&mut self, rows: usize, cols: usize) -> Option<usize> {
        if self.locked() {
            return None;
        }
        self.checkpoint(EditKind::Other);
        let at = self.sel.head.para.min(self.doc.paras.len() - 1);
        let t = Para::table(None, None, Grid::plain(vec![vec![String::new(); cols]; rows]));
        let p = &self.doc.paras[at];
        let idx = if p.kind == Kind::Normal && p.is_empty() {
            self.doc.paras[at] = t;
            at
        } else {
            self.doc.paras.insert(at + 1, t);
            at + 1
        };
        // A paragraph after the table, so there is somewhere to type.
        if idx + 1 >= self.doc.paras.len() {
            self.doc.paras.push(Para::new(Kind::Normal, Vec::new()));
        }
        self.sel = Selection { anchor: Pos::new(idx, 0), head: Pos::new(idx, 0) };
        self.moved();
        Some(idx)
    }

    /// The table cell being typed in (or the last of several selected): its
    /// table's paragraph, row and column.
    pub fn cell_at_caret(&self) -> Option<(usize, usize, usize)> {
        match &self.cell_edit {
            Some(c) => Some((c.para, c.r, c.c)),
            None => self.cells_selected().and(self.cell_sel).map(|s| (s.para, s.head.0, s.head.1)),
        }
    }

    /// Type in another cell of the table (after its rows or columns changed).
    pub fn enter_cell(&mut self, para: usize, r: usize, c: usize) {
        if let Some(g) = self.doc.paras.get(para).and_then(|p| p.grid.as_deref()).filter(|g| r < g.rows() && c < g.cols()) {
            let (r, c) = g.origin(r, c);
            self.cell_edit = Some(CellEdit::new(para, r, c, g));
            self.cell_sel = None;
            // Its own undo step.
            self.last_edit = None;
        }
    }

    fn cell_id(&self) -> egui::Id {
        egui::Id::new(("cell-edit", self.id))
    }

    /// The keyboard is in this document, a cell of one of its tables included.
    pub fn owns_focus(&self, id: egui::Id) -> bool {
        id == self.id || (self.cell_edit.is_some() && id == self.cell_id())
    }

    /// Run a formatting command on what is selected in the cell being typed
    /// in, or on all of the selected cells: the cell's paragraphs stand in for
    /// the document while it runs.
    /// False when no cell is.
    pub fn in_cell(&mut self, mut f: impl FnMut(&mut Editor)) -> bool {
        let Some(mut ce) = self.cell_edit.take() else { return self.in_selected_cells(&mut f) };
        let grid = self.doc.paras.get(ce.para).and_then(|p| p.table_grid()).filter(|g| ce.r < g.rows() && ce.c < g.cols());
        let Some(mut g) = grid.filter(|_| !self.locked()) else { return true };
        let cell = g.cell(ce.r, ce.c);
        let (paras, sel) = (std::mem::replace(&mut self.doc.paras, cell.paras.clone()), self.sel);
        let threads = self.doc.threads.clone();
        self.sel = Selection { anchor: cell.pos(ce.sel.0), head: cell.pos(ce.sel.1) };
        self.typing_marks = ce.marks.take();
        self.quiet = true;
        f(self);
        self.quiet = false;
        ce.marks = self.typing_marks.take();
        let new = std::mem::replace(&mut self.doc.paras, paras);
        let at = std::mem::replace(&mut self.sel, sel);
        ce.focus = true;
        if new != cell.paras {
            // The step before it has the comments there were then.
            let threads = std::mem::replace(&mut self.doc.threads, threads);
            self.checkpoint(EditKind::Other);
            self.doc.threads = threads;
            g.set_cell(ce.r, ce.c, Cell { header: cell.header, tc_pr: cell.tc_pr.clone(), ..Cell::of(new) });
            ce.text = g.text[ce.r][ce.c].clone();
            let cell = g.cell(ce.r, ce.c);
            ce.sel = (cell.char_at(at.anchor), cell.char_at(at.head));
            self.set_table_grid(ce.para, g, false);
        }
        self.cell_edit = Some(ce);
        true
    }

    /// The cells of the table at paragraph `i`.
    pub fn table_grid(&self, i: usize) -> Option<Grid> {
        self.doc.paras.get(i).and_then(|p| p.table_grid())
    }

    /// Set the cells of the table at `i` (`snapshot` once per editing session
    /// so one Undo reverts it all).
    pub fn set_table_grid(&mut self, i: usize, grid: Grid, snapshot: bool) -> bool {
        if self.locked() || !self.doc.paras.get(i).is_some_and(|p| p.kind == Kind::Raw) {
            return false;
        }
        if snapshot {
            self.checkpoint(EditKind::Other);
        }
        self.doc.paras[i].set_table_grid(grid);
        self.doc.paras[i].touch();
        true
    }

    pub fn delete_table(&mut self, i: usize) -> bool {
        if self.locked() || !self.doc.paras.get(i).is_some_and(|p| p.kind == Kind::Raw) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.doc.paras.remove(i);
        self.doc.ensure_nonempty();
        let c = self.doc.clamp(Pos::new(i.min(self.doc.paras.len() - 1), 0));
        self.sel = Selection { anchor: c, head: c };
        self.moved();
        true
    }

    /// Increase / Decrease Font Size by 1 pt (`adjustFontSize`): each run
    /// moves from its own effective size, 1 to 409 pt. A caret changes what
    /// is typed next.
    pub fn adjust_font_size(&mut self, delta: i32, display: &Display) -> bool {
        if self.locked() {
            return false;
        }
        let nudge = |pt: f32| ((pt + delta as f32).clamp(1.0, 409.0) * 2.0).round() as u32;
        if self.sel.is_empty() {
            let h = self.sel.head;
            let kind = self.doc.paras[h.para].kind;
            let mut m = self.typing_marks.clone().unwrap_or_else(|| self.doc.paras[h.para].marks_at(h.offset));
            m.size = Some(nudge(display.run_pt(kind, &m)));
            self.typing_marks = Some(m);
            return true;
        }
        let (a, b) = self.fmt_range();
        self.checkpoint(EditKind::Other);
        self.doc.apply_marks_kind(a, b, |k, m| m.size = Some(nudge(display.run_pt(k, m))));
        self.bridge_sizes(a, b, display);
        true
    }

    /// Font Size picker: every run in the selection (or what is typed next)
    /// becomes exactly `pt` points.
    pub fn set_font_size(&mut self, pt: f32, display: &Display) -> bool {
        if self.locked() {
            return false;
        }
        let half = (pt * 2.0).round() as u32;
        if self.sel.is_empty() {
            let h = self.sel.head;
            let mut m = self.typing_marks.clone().unwrap_or_else(|| self.doc.paras[h.para].marks_at(h.offset));
            m.size = Some(half);
            self.typing_marks = Some(m);
            return true;
        }
        let (a, b) = self.fmt_range();
        self.checkpoint(EditKind::Other);
        self.doc.apply_marks(a, b, |m| m.size = Some(half));
        self.bridge_sizes(a, b, display);
        true
    }

    /// Ctrl+Shift+F11 / the Background button.
    pub fn set_font_color(&mut self, color: Option<&str>) -> bool {
        self.color_edit(|d, a, b| d.set_font_color(a, b, color))
    }

    /// Paint the selection with a picked swatch (`setHighlightColor` /
    /// `setShadingColor`; None strips).
    pub fn paint(&mut self, shading: bool, color: Option<&str>) -> bool {
        let underlined_only = self.underlined_only;
        let mut painted = Vec::new();
        self.color_edit(|d, a, b| {
            if a == b {
                return false;
            }
            let c = color.map(|c| if shading { c.to_uppercase() } else { c.to_string() });
            // A pick paints, so "Highlight underlined text only" applies;
            // "no colour" clears the whole selection.
            let pieces = if c.is_some() && underlined_only { d.underlined_pieces(a, b) } else { vec![(a, b)] };
            if pieces.is_empty() {
                return false;
            }
            for &(f, t) in &pieces {
                d.apply_marks(f, t, |m| if shading { m.shading = c.clone() } else { m.highlight = c.clone() });
            }
            if c.is_some() && underlined_only {
                painted = pieces;
            }
            true
        }) && {
            self.bridge_paint(self.sel.from(), self.sel.to(), painted);
            true
        }
    }

    // ---------- document and card cleanup ----------

    /// Convert (Cited) Analytics to Tags.
    pub fn analytics_to_tags(&mut self, cited_only: bool) -> Option<&'static str> {
        let (a, b) = (self.sel.from(), self.sel.to());
        let ok = self.color_edit(|d, _, _| d.analytics_to_tags(a, b, cited_only) > 0);
        (!ok).then_some(if cited_only { "No analytics with a cite to convert" } else { "No analytics to convert" })
    }

    pub fn remove_links(&mut self) -> Option<&'static str> {
        (!self.color_edit(|d, a, b| d.remove_links(a, b))).then_some("No hyperlinks to remove")
    }

    /// Link URLs: the notice the TS app shows.
    pub fn link_urls(&mut self) -> String {
        let mut n = 0;
        self.color_edit(|d, a, b| {
            n = d.link_urls(a, b);
            n > 0
        });
        if n == 0 { "No unlinked URLs found.".into() } else { format!("Linked {n} URL{}.", if n == 1 { "" } else { "s" }) }
    }

    pub fn fix_formatting_gaps(&mut self, pt: &dyn Fn(&Marks) -> f32) -> Option<&'static str> {
        let class = self.gap_class;
        (!self.color_edit(|d, a, b| d.fix_formatting_gaps(a, b, class, pt))).then_some("No formatting gaps to fix")
    }

    pub fn extract_undertag(&mut self) -> Option<&'static str> {
        if self.locked() {
            return None;
        }
        let mut d = self.doc.clone();
        let Some(p) = d.extract_undertag(self.sel.from(), self.sel.to(), self.undertag_quotes) else {
            return Some("Select text inside a card to extract an undertag");
        };
        self.checkpoint(EditKind::Other);
        self.doc = d;
        self.sel = Selection::caret(p);
        self.moved();
        None
    }

    /// The link run around `p`: the char after it, else the one before.
    fn link_run(&self, p: Pos) -> Option<(usize, usize, String)> {
        let para = &self.doc.paras[p.para];
        let links: Vec<Option<String>> = para.runs.iter().flat_map(|r| std::iter::repeat_n(r.marks.link.clone(), r.text.chars().count())).collect();
        let at = if links.get(p.offset).is_some_and(|l| l.is_some()) {
            p.offset
        } else if p.offset > 0 && links.get(p.offset - 1).is_some_and(|l| l.is_some()) {
            p.offset - 1
        } else {
            return None;
        };
        let href = links[at].clone()?;
        let (mut a, mut b) = (at, at + 1);
        while a > 0 && links[a - 1].as_deref() == Some(href.as_str()) {
            a -= 1;
        }
        while b < links.len() && links[b].as_deref() == Some(href.as_str()) {
            b += 1;
        }
        Some((a, b, href))
    }

    /// Ctrl+K (`toggleOrCreateLink`): unlink the link at the cursor or in
    /// the selection; otherwise ask the app for text and address.
    pub fn toggle_link(&mut self) -> Option<&'static str> {
        if self.locked() {
            return None;
        }
        if self.sel.is_empty() {
            let Some((a, b, _)) = self.link_run(self.sel.head) else {
                return Some("Select text to add a hyperlink, or place the cursor in an existing link to remove it.");
            };
            let k = self.sel.head.para;
            self.checkpoint(EditKind::Other);
            self.doc.apply_marks(Pos::new(k, a), Pos::new(k, b), |m| m.link = None);
            return None;
        }
        let (from, to) = (self.sel.from(), self.sel.to());
        if self.doc.slice(from, to).iter().any(|p| p.runs.iter().any(|r| r.marks.link.is_some())) {
            self.checkpoint(EditKind::Other);
            self.doc.apply_marks(from, to, |m| m.link = None);
            return None;
        }
        let raw = self.doc.text_in(from, to).replace('\n', " ");
        let text = raw.trim().to_string();
        if text.is_empty() {
            return Some("Select some text to add a hyperlink.");
        }
        let lead = raw.chars().count() - raw.trim_start().chars().count();
        let trail = raw.chars().count() - raw.trim_end().chars().count();
        let a = if lead > 0 && from.offset + lead <= self.doc.paras[from.para].len() { Pos::new(from.para, from.offset + lead) } else { from };
        let b = if trail > 0 && to.offset >= trail { Pos::new(to.para, to.offset - trail) } else { to };
        let href = cardmirror_core::cleanup::detect_link_href(&text).unwrap_or_default();
        self.link_request = Some(LinkRequest { edit: false, from: a, to: b, text, href });
        None
    }

    /// Point the link at `from..to` somewhere else, or with no address take it off.
    pub fn set_link(&mut self, from: Pos, to: Pos, href: &str) {
        if self.locked() {
            return;
        }
        let href = href.trim();
        self.checkpoint(EditKind::Other);
        self.doc.apply_marks(from, to, |m| m.link = (!href.is_empty()).then(|| href.to_string()));
    }

    /// Finish Add Hyperlink: unchanged text keeps its formatting; new
    /// text replaces the selection.
    pub fn apply_link(&mut self, req: &LinkRequest, text: &str, href: &str) {
        let href = href.trim().to_string();
        if href.is_empty() || self.locked() {
            return;
        }
        let text = text.trim();
        self.checkpoint(EditKind::Other);
        if text == req.text || text.is_empty() {
            self.doc.apply_marks(req.from, req.to, |m| m.link = Some(href.clone()));
        } else {
            let mut marks = self.doc.paras[req.from.para].marks_at(req.from.offset + 1);
            marks.link = Some(href.clone());
            let a = self.doc.delete(req.from, req.to);
            let end = self.doc.insert_text(a, text, &marks);
            self.sel = Selection::caret(end);
        }
    }

    // ---------- Repair Paragraph Integrity ----------

    fn repair_head(&self) -> Option<usize> {
        let r = self.repair.as_ref()?;
        self.doc.paras.iter().position(|p| p.id.as_deref() == Some(r.head_id.as_str()))
    }

    /// Open the workflow on the card at the cursor.
    pub fn repair_open(&mut self) -> Result<(), &'static str> {
        let h = cardmirror_core::cites::card_head(&self.doc, self.sel.head.para).ok_or("Put the cursor in a card first.")?;
        let id = self.doc.paras[h].id.clone().ok_or("Put the cursor in a card first.")?;
        self.repair = Some(Repair { head_id: id, hint: REPAIR_HINT.into(), ..Default::default() });
        Ok(())
    }

    fn repair_rescan(&mut self) {
        let Some(h) = self.repair_head() else {
            self.repair = None;
            return;
        };
        let r = self.repair.as_mut().unwrap();
        r.matches = cardmirror_core::cleanup::repair_matches(&self.doc, h, &r.query);
    }

    /// The phrase changed.
    pub fn repair_query(&mut self, q: &str) {
        let Some(r) = self.repair.as_mut() else { return };
        r.query = q.to_string();
        self.repair_rescan();
        let Some(r) = self.repair.as_mut() else { return };
        r.hint = match r.matches.len() {
            _ if r.query.trim().is_empty() => REPAIR_HINT.into(),
            0 => "No match in this card.".into(),
            1 => "One match — Enter to break before it, or Ctrl-Enter to break and indent.".into(),
            n => format!("{n} matches — keep typing to narrow to one."),
        };
        if let Some(&(k, a, _)) = r.matches.first().filter(|_| r.matches.len() == 1) {
            self.sel = Selection::caret(Pos::new(k, a));
            self.scroll_to_cursor = true;
        }
    }

    fn repair_note(&self) -> String {
        let n = self.repair.as_ref().map_or(0, |r| r.designated.len());
        if n == 0 { String::new() } else { format!(" ({n} paragraph{} marked to indent on exit)", if n == 1 { "" } else { "s" }) }
    }

    /// Enter (or Ctrl-Enter: also mark for indent) on a single match.
    /// True when something happened.
    pub fn repair_confirm(&mut self, designate: bool) -> bool {
        let Some(r) = self.repair.as_ref() else { return false };
        if r.matches.len() != 1 || self.locked() {
            return false;
        }
        let (k, a, _) = r.matches[0];
        let hint;
        if a == 0 {
            if !designate {
                return false;
            }
            let r = self.repair.as_mut().unwrap();
            r.designated.push(k);
            r.actions.push((None, true));
            hint = format!("Marked for indent — it already starts a line.{} Esc to apply and exit.", self.repair_note());
        } else {
            self.checkpoint(EditKind::Other);
            self.doc.split_para(Pos::new(k, a));
            self.sel = Selection::caret(Pos::new(k + 1, 0));
            self.scroll_to_cursor = true;
            let r = self.repair.as_mut().unwrap();
            for d in &mut r.designated {
                if *d > k {
                    *d += 1;
                }
            }
            if designate {
                r.designated.push(k + 1);
            }
            r.actions.push((Some(k), designate));
            let note = self.repair_note();
            hint = if designate {
                format!("Paragraph break added and marked for indent.{note} Esc to apply and exit.")
            } else {
                format!("Paragraph break added.{note} Type the next phrase, or Esc to exit.")
            };
        }
        let r = self.repair.as_mut().unwrap();
        r.query.clear();
        r.matches.clear();
        r.hint = hint;
        true
    }

    /// Ctrl+Z while the bar is open: reverse this session's last action only.
    pub fn repair_undo(&mut self) {
        let Some(r) = self.repair.as_mut() else { return };
        let Some((split, designate)) = r.actions.pop() else { return };
        if designate {
            r.designated.pop();
        }
        if let Some(k) = split {
            for d in &mut r.designated {
                if *d > k {
                    *d -= 1;
                }
            }
            self.undo();
        }
        let note = self.repair_note();
        let r = self.repair.as_mut().unwrap();
        r.query.clear();
        r.matches.clear();
        r.hint = format!("{}{note} Type the next phrase, or Esc to exit.", if split.is_none() { "Removed the last indent mark." } else { "Undid the last paragraph break." });
    }

    /// Esc: indent the marked paragraphs (one undo step) and close.
    pub fn repair_close(&mut self) {
        let Some(r) = self.repair.take() else { return };
        let h = self.doc.paras.iter().position(|p| p.id.as_deref() == Some(r.head_id.as_str()));
        let Some(h) = h else { return };
        let range = self.doc.card_range(h);
        let mut ds: Vec<usize> = r.designated.into_iter().filter(|d| range.contains(d) && *d != h).collect();
        ds.sort_unstable();
        ds.dedup();
        if ds.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        for d in ds {
            let p = &mut self.doc.paras[d];
            p.indent += 720;
            p.touch();
        }
    }

    // ---------- spellcheck ----------

    /// Misspelled ranges of paragraph `i`, from the cache when current.
    fn misspellings(&mut self, i: usize) -> Vec<(usize, usize)> {
        let Some(sp) = self.spell.clone() else { return Vec::new() };
        self.spell_cache.resize_with(self.doc.paras.len(), || None);
        let mut sp = sp.lock().unwrap();
        let key = (self.doc.paras[i].rev, sp.generation, self.spell_skip_names);
        if let Some((r, g, s, v)) = &self.spell_cache[i] {
            if (*r, *g, *s) == key {
                return v.clone();
            }
        }
        let mut check = |w: &str| sp.is_correct(w);
        let v = cardmirror_core::spell::misspelled(&self.doc.paras[i], &mut check, self.spell_skip_names);
        self.spell_cache[i] = Some((key.0, key.1, key.2, v.clone()));
        v
    }

    fn replace_word(&mut self, k: usize, a: usize, b: usize, with: &str) {
        if self.locked() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let marks = self.doc.paras[k].marks_at(a + 1);
        let at = self.doc.delete(Pos::new(k, a), Pos::new(k, b));
        let end = self.doc.insert_text(at, with, &marks);
        self.sel = Selection::caret(end);
    }

    fn selected_cards(&self) -> Vec<usize> {
        cardmirror_core::colors::cards_for_selection(&self.doc, self.sel.from(), self.sel.to())
    }

    /// The Card menu's one highlighting row: true = Rehighlight Card.
    pub fn offers_rehighlight(&self) -> bool {
        let heads = self.selected_cards();
        let depth = self.undo.len();
        !cardmirror_core::colors::cards_have_highlight(&self.doc, &heads)
            && self.hl_stash.iter().any(|(s, d)| *d <= depth && self.doc.can_rehighlight(&heads, s))
    }

    pub fn unhighlight_card(&mut self) -> bool {
        if self.locked() {
            return false;
        }
        let heads = self.selected_cards();
        if !cardmirror_core::colors::cards_have_highlight(&self.doc, &heads) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        let stash = self.doc.unhighlight_cards(&heads);
        self.hl_stash.push((stash, self.undo.len()));
        if self.hl_stash.len() > 16 {
            self.hl_stash.remove(0);
        }
        true
    }

    pub fn rehighlight_card(&mut self) -> bool {
        if self.locked() || !self.offers_rehighlight() {
            return false;
        }
        let heads = self.selected_cards();
        self.checkpoint(EditKind::Other);
        let depth = self.undo.len() - 1;
        let mut any = false;
        for (s, d) in self.hl_stash.iter_mut().rev() {
            if *d <= depth {
                any |= self.doc.rehighlight_cards(&heads, s);
            }
        }
        self.hl_stash.retain(|(s, _)| !s.is_empty());
        any
    }

    /// F12: clear formatting (keeps highlighting unless `strip_highlight`).
    pub fn clear_formatting(&mut self, strip_highlight: bool) {
        if self.locked() {
            return;
        }
        self.checkpoint(EditKind::Other);
        self.doc.clear_to_normal(self.sel.from(), self.sel.to(), strip_highlight);
    }

    /// F4–F7 and friends: the selected paragraphs' style. The same style
    /// again resets their size, color and indent (F12 takes the style off).
    pub fn set_kind(&mut self, kind: Kind) {
        if self.locked() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let (a, b) = self.typed_over();
        self.doc.restyle(a, b, kind);
    }

    /// The F3 family. Returns a message when nothing happened.
    pub fn condense_cmd(&mut self, mode: CondenseMode) -> Option<&'static str> {
        if self.locked() {
            return None;
        }
        let (a, b) = (self.sel.from(), self.sel.to());
        let mut d = self.doc.clone();
        let changed = match mode {
            CondenseMode::Default => {
                if self.paragraph_integrity {
                    d.condense_clean(a, b)
                } else {
                    d.condense_merge_mode(a, b, self.use_pilcrows, self.heading_mode)
                }
            }
            CondenseMode::Spaces => d.condense_merge_mode(a, b, false, self.heading_mode),
            CondenseMode::Pilcrows => d.condense_merge_mode(a, b, true, self.heading_mode),
            CondenseMode::Uncondense => d.uncondense(a, b),
            CondenseMode::ToggleCase => d.toggle_case(a, b),
            CondenseMode::Warning => match d.condense_with_warning(a, b, &self.warning_pause, &self.warning_resume) {
                Ok(_) => true,
                Err(e) => return Some(e),
            },
        };
        if !changed {
            return Some(match mode {
                CondenseMode::ToggleCase => "Select some text to change its case",
                CondenseMode::Uncondense => "No pilcrows to split at here",
                _ => "Put the cursor in a card, or select paragraphs, to condense",
            });
        }
        self.checkpoint(EditKind::Other);
        // The caret stays by the text it was in, whichever paragraph that is
        // in now.
        let extra = if mode == CondenseMode::Warning { self.warning_pause.chars().filter(|c| solid(*c)).count() } else { 0 };
        let marks = [self.sel.anchor, self.sel.head].map(|p| (solid_before(&self.doc, p) + extra, p.offset == 0));
        self.doc = d;
        let [anchor, head] = marks.map(|(n, start)| at_solid(&self.doc, n, start));
        self.sel = match mode {
            CondenseMode::ToggleCase => Selection { anchor: self.doc.clamp(self.sel.anchor), head: self.doc.clamp(self.sel.head) },
            CondenseMode::Default => Selection { anchor, head },
            _ => Selection::caret(head),
        };
        self.moved();
        None
    }

    /// F3 as the ribbon's Condense button runs it.
    pub fn condense(&mut self) -> Option<&'static str> {
        self.condense_cmd(CondenseMode::Default)
    }

    /// Mark exactly what is selected, spaces and all (the benchmark's sweep).
    pub fn mark_selected(&mut self, f: impl Fn(&mut Marks)) {
        if !self.locked() {
            self.checkpoint(EditKind::Other);
            self.doc.apply_marks(self.sel.from(), self.sel.to(), f);
        }
    }

    /// Tab: a tab, or with whole paragraphs selected, half an inch of indent
    /// on every paragraph the selection touches. Shift+Tab takes that back.
    pub fn indent(&mut self, out: bool) {
        if self.locked() {
            return;
        }
        let (a, b) = (self.sel.from(), self.sel.to());
        let whole = |i: usize| (i > a.para || a.offset == 0) && (i < b.para || b.offset == self.doc.paras[i].len());
        if !out && (a == b || !(a.para..=b.para).any(whole)) {
            return self.insert_text("\t");
        }
        if out && !(a.para..=b.para).any(|i| self.doc.paras[i].indent > 0) {
            return;
        }
        self.checkpoint(EditKind::Other);
        for i in a.para..=b.para {
            let p = &mut self.doc.paras[i];
            if p.kind != Kind::Raw {
                p.indent = if out { p.indent.saturating_sub(720) } else { p.indent + 720 };
                p.touch();
            }
        }
    }

    pub fn scroll_top(&self) -> f32 {
        self.last_scroll_top
    }

    /// Forget every line laid out so far (the benchmark's relayout).
    pub fn relayout(&mut self) {
        self.layouts.clear();
        self.tbl_layouts.clear();
    }

    /// Move the cursor to a paragraph and scroll it into view.
    pub fn jump_to(&mut self, para: usize) {
        let para = para.min(self.doc.paras.len() - 1);
        self.sel = Selection::caret(Pos::new(para, 0));
        self.scroll_to_para = Some(para);
        self.request_focus = true;
    }

    /// The heading the cursor is under, for "send to speech" and the outline.
    pub fn current_heading(&self) -> Option<usize> {
        let mut i = self.sel.head.para;
        loop {
            if self.doc.paras[i].kind.outline_level().is_some() {
                return Some(i);
            }
            if i == 0 {
                return None;
            }
            i -= 1;
        }
    }

    /// What a send takes (`takeSendSlice`): the whole cards and sections of the
    /// selection, which grows to show them, or of each piece of a split
    /// selection; else the card or section the cursor is in.
    pub fn take_unit(&mut self) -> Vec<Para> {
        let copy = |d: &Doc, r: std::ops::Range<usize>| d.paras[r].iter().map(|p| Para { zone: None, ..p.clone() }).collect::<Vec<_>>();
        if self.sel.is_empty() && !self.shadow.matches.is_empty() {
            let mut all: Vec<std::ops::Range<usize>> = self.shadow.matches.iter().filter_map(|&(a, b)| self.doc.send_range(a, b)).collect();
            all.sort_by_key(|r| r.start);
            let mut merged: Vec<std::ops::Range<usize>> = Vec::new();
            for r in all {
                match merged.last_mut() {
                    Some(l) if r.start <= l.end => l.end = l.end.max(r.end),
                    _ => merged.push(r),
                }
            }
            return merged.into_iter().flat_map(|r| copy(&self.doc, r)).collect();
        }
        if self.sel.is_empty() {
            return self.doc.enclosing_unit(self.sel.head.para).map_or_else(Vec::new, |r| copy(&self.doc, r));
        }
        let Some(r) = self.doc.send_range(self.sel.from(), self.sel.to()) else { return Vec::new() };
        self.sel = Selection { anchor: Pos::new(r.start, 0), head: Pos::new(r.end - 1, self.doc.paras[r.end - 1].len()) };
        copy(&self.doc, r)
    }

    /// Insert whole paragraphs after the cursor's paragraph (send to speech).
    /// Send-to-speech placement (`insertSpeechSlice`): at the end (a blank
    /// last line is filled), or at the cursor, where a blank body line is
    /// filled and otherwise the paragraphs land between cards, at the
    /// nearer edge of the card the cursor is in, never splitting it.
    pub fn send_paras(&mut self, paras: &[Para], at_end: bool) {
        if paras.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let mut items: Vec<Para> = paras.to_vec();
        for p in &mut items {
            if p.kind.is_heading() {
                p.id = Some(cardmirror_core::new_heading_id());
            }
            p.zone = None;
            p.touch();
        }
        let blank = |d: &Doc, i: usize| d.paras[i].kind == Kind::Normal && d.paras[i].is_empty();
        let last = self.doc.paras.len() - 1;
        let (at, replace) = if at_end {
            if blank(&self.doc, last) { (last, true) } else { (last + 1, false) }
        } else {
            let h = self.sel.head;
            let has_heading = items.iter().any(|p| p.kind.is_heading());
            if self.sel.is_empty() && blank(&self.doc, h.para) && cardmirror_core::cites::card_head(&self.doc, h.para).is_none() {
                (h.para, true)
            } else if let Some(head) = cardmirror_core::cites::card_head(&self.doc, h.para).filter(|_| has_heading) {
                let r = self.doc.card_range(head);
                (if h.para - head < r.end - h.para { head } else { r.end }, false)
            } else {
                (h.para + 1, false)
            }
        };
        if replace {
            self.doc.paras.remove(at);
        }
        let n = items.len();
        for (k, p) in items.into_iter().enumerate() {
            self.doc.paras.insert(at + k, p);
        }
        let end = at + n - 1;
        self.sel = Selection::caret(Pos::new(end, self.doc.paras[end].len()));
        self.scroll_to_cursor = true;
    }

    fn moved(&mut self) {
        self.goal_x = None;
        self.scroll_to_cursor = true;
    }

    /// Emoji made of several characters in a paragraph (skin tones, flags),
    /// as ranges: the caret takes each as one.
    fn joined_emoji(&self, para: usize) -> Vec<(usize, usize)> {
        let p = &self.doc.paras[para];
        if !p.runs.iter().any(|r| r.text.chars().any(|c| matches!(c, '\u{200D}' | '\u{20E3}' | '\u{FE0F}' | '\u{1F1E6}'..='\u{1F1FF}' | '\u{1F3FB}'..='\u{1F3FF}'))) {
            return Vec::new();
        }
        let text = p.text();
        let (mut out, mut at, mut rest) = (Vec::new(), 0, text.as_str());
        while let Some(c) = rest.chars().next() {
            let n = egui::epaint::text::emoji_cluster_len(rest);
            let (s, r) = rest.split_at(n.unwrap_or(c.len_utf8()));
            let len = s.chars().count();
            if n.is_some() {
                out.push((at, at + len));
            }
            at += len;
            rest = r;
        }
        out
    }

    fn prev_pos(&self, p: Pos) -> Pos {
        if let Some((a, _)) = self.joined_emoji(p.para).into_iter().find(|&(a, b)| a < p.offset && p.offset <= b) {
            Pos::new(p.para, a)
        } else if p.offset > 0 {
            Pos::new(p.para, p.offset - 1)
        } else if p.para > 0 {
            Pos::new(p.para - 1, self.doc.paras[p.para - 1].len())
        } else {
            p
        }
    }

    fn next_pos(&self, p: Pos) -> Pos {
        if let Some((_, b)) = self.joined_emoji(p.para).into_iter().find(|&(a, b)| a <= p.offset && p.offset < b) {
            Pos::new(p.para, b)
        } else if p.offset < self.doc.paras[p.para].len() {
            Pos::new(p.para, p.offset + 1)
        } else if p.para + 1 < self.doc.paras.len() {
            Pos::new(p.para + 1, 0)
        } else {
            p
        }
    }

    // ---------- layout ----------

    /// Give each paragraph the layout made for it. An edit that adds, removes
    /// or moves paragraphs shifts every one after it, and laying those out
    /// again takes a tenth of a second and more in a long document.
    fn realign_layouts(&mut self) {
        let n = self.doc.paras.len();
        let fits = |l: &Option<Layout>, p: &Para| l.as_ref().is_some_and(|l| l.rev == p.rev);
        // Read mode's layouts can cover several paragraphs: those stay put.
        if !self.read_mode && (self.layouts.len() != n || self.layouts.iter().zip(&self.doc.paras).filter(|(l, p)| !fits(l, p)).count() > 1) {
            let mut old = std::mem::take(&mut self.layouts);
            let mut kept: Vec<Option<Layout>> = Vec::with_capacity(n);
            for (i, p) in self.doc.paras.iter().enumerate() {
                kept.push(old.get_mut(i).filter(|l| fits(l, p)).and_then(Option::take));
            }
            let mut moved: std::collections::HashMap<u64, Layout> = old.into_iter().flatten().map(|l| (l.rev, l)).collect();
            for (l, p) in kept.iter_mut().zip(&self.doc.paras).filter(|(l, _)| l.is_none()) {
                *l = moved.remove(&p.rev);
            }
            self.layouts = kept;
        }
        self.layouts.resize_with(n, || None);
    }

    fn ensure_layouts(&mut self, ui: &Ui, display: &Display, wrap: f32) {
        // The override slots go by how much each color is used in this document.
        let ranked;
        let display = if display.override_highlight || display.override_shading {
            let mut d = display.clone();
            d.rank = self.color_rank();
            ranked = d;
            &ranked
        } else {
            display
        };
        // Where each paragraph sits, for the per-style alignment.
        let mut places = Vec::with_capacity(self.doc.paras.len());
        let mut place = crate::display::Place::Loose;
        for p in &self.doc.paras {
            match p.kind {
                Kind::Tag => place = crate::display::Place::InCard,
                Kind::Analytic => place = crate::display::Place::InAnalyticUnit,
                Kind::Pocket | Kind::Hat | Kind::Block => place = crate::display::Place::Loose,
                _ => {}
            }
            places.push(if matches!(p.kind, Kind::Normal | Kind::Undertag | Kind::Raw) { place } else { crate::display::Place::Loose });
        }
        let probe = ui.fonts(|f| f.layout_no_wrap("x".into(), egui::FontId::monospace(11.0), egui::Color32::WHITE));
        if self.font_probe.as_ref().is_some_and(|p| !std::sync::Arc::ptr_eq(p, &probe)) {
            self.font_epoch += 1;
        }
        self.font_probe = Some(probe);
        let key = {
            use std::hash::{Hash, Hasher};
            let mut h = std::collections::hash_map::DefaultHasher::new();
            wrap.to_bits().hash(&mut h);
            format!("{display:?}").hash(&mut h);
            let pal = display.palette();
            (pal.text, pal.page).hash(&mut h);
            self.read_mode.hash(&mut h);
            self.reader_view.hash(&mut h);
            self.font_epoch.hash(&mut h);
            h.finish()
        };
        if self.lay_with.as_ref().is_none_or(|l| l.0 != key) {
            self.lay_with = Some((key, Arc::new(display.clone()), ui.ctx().clone()));
        }
        // How many paragraphs laid out this time also keep their galley. An
        // edit's few do; a whole document's are measured and dropped.
        let mut keep = 200usize;
        self.realign_layouts();
        self.tops.clear();
        self.notes_before.clear();
        let (mut fns, mut ens) = (0u32, 0u32);
        let numbers: Vec<Option<(String, bool)>> = if display.show_numbering {
            self.doc
                .numbering()
                .into_iter()
                .map(|l| l.map(|l| (display.number_text(&l), !l.sub || display.sub_bold)))
                .collect()
        } else {
            vec![None; self.doc.paras.len()]
        };
        // Card numbering indent (display-only): a number is 1 step of 1.6 em,
        // a letter 2; the tag line alone or the whole card.
        self.num_indent = vec![0.0; self.doc.paras.len()];
        // A card's own edge (`.pmd-card`: a 2 px border and 8 px of padding).
        let mut k = 0;
        while k < self.doc.paras.len() {
            let end = if matches!(self.doc.paras[k].kind, Kind::Tag | Kind::Analytic) { self.doc.card_range(k).end.max(k + 1) } else { k + 1 };
            if matches!(self.doc.paras[k].kind, Kind::Tag | Kind::Analytic) {
                self.num_indent[k..end].fill(CARD_EDGE);
            }
            k = end;
        }
        if display.show_numbering {
            let labels = self.doc.numbering();
            let em = display.px(display.body_pt);
            for (s, l) in labels.iter().enumerate() {
                let Some(l) = l else { continue };
                let mode = if l.sub { &display.sub_indent } else { &display.num_indent };
                let px = (if l.sub { 2.0 } else { 1.0 }) * 1.6 * em;
                match mode.as_str() {
                    "tag" => self.num_indent[s] += px,
                    "card" => {
                        for k in self.doc.card_range(s) {
                            self.num_indent[k] += px;
                        }
                    }
                    _ => {}
                }
            }
        }
        // Turn text after a mark red (`markUnreadAfterMarker`): which runs.
        let mut unread: Vec<Vec<(usize, usize)>> = vec![Vec::new(); self.doc.paras.len()];
        self.pills = display.marker_pill;
        if display.mark_unread || display.marker_pill {
            for (a, b) in self.doc.unread_ranges() {
                unread[a.para].push((a.offset, b.offset));
            }
        }
        // Read mode flows a card's body paragraphs into one (the desktop's
        // `display: contents`), unless Convert's paragraph integrity is on.
        let n = self.doc.paras.len();
        self.fused = vec![None; n];
        self.fuse_groups.clear();
        if self.read_mode && !self.reader_view && !display.read.paragraph_integrity {
            let body = |k: usize| self.doc.paras[k].kind == Kind::Normal && !self.doc.paras[k].has_cite() && !(k > 0 && cardmirror_core::export::bold_cite(&self.doc.paras[k], Some(&self.doc.paras[k - 1])));
            // A table inside a card flows its highlighted cell text inline.
            let mut trs: std::collections::HashMap<usize, usize> = std::collections::HashMap::new();
            let mut tbl_text: std::collections::HashMap<usize, String> = std::collections::HashMap::new();
            for k in 0..n {
                let p = &self.doc.paras[k];
                if p.kind == Kind::Raw && !p.table.is_empty() {
                    let t = self.table_read.entry(p.rev).or_insert_with(|| p.table_read_text()).clone();
                    trs.insert(k, t.chars().count());
                    tbl_text.insert(k, t);
                }
            }
            if self.table_read.len() > 256 {
                let live: std::collections::HashSet<u64> = self.doc.paras.iter().map(|p| p.rev).collect();
                self.table_read.retain(|r, _| live.contains(r));
            }
            let is_tbl = |k: usize| trs.contains_key(&k);
            let visible = |k: usize| match trs.get(&k) {
                Some(&c) => c > 0,
                None => cardmirror_core::readmode::hidden_runs(&self.doc.paras, k, &display.read).iter().any(|h| !h),
            };
            let size = |k: usize| trs.get(&k).copied().unwrap_or_else(|| self.doc.paras[k].len());
            let mut in_card = false;
            let mut k = 0;
            while k < n {
                match self.doc.paras[k].kind {
                    Kind::Tag | Kind::Analytic => in_card = true,
                    Kind::Pocket | Kind::Hat | Kind::Block => in_card = false,
                    _ => {}
                }
                if in_card && (body(k) || is_tbl(k)) {
                    let mut e = k;
                    while e + 1 < n && (body(e + 1) || is_tbl(e + 1)) && self.doc.paras[e + 1].zone == self.doc.paras[k].zone {
                        e += 1;
                    }
                    if let Some(lead) = (k..=e).find(|&j| visible(j) && !is_tbl(j)).filter(|&l| l < e) {
                        // Where each paragraph's text starts in the flowed one: a
                        // space joins two that both have something to read.
                        let (mut chars, mut seen, mut bases) = (0usize, false, Vec::new());
                        for j in lead..=e {
                            let vis = visible(j);
                            if seen && vis {
                                chars += 1;
                            }
                            bases.push((j, chars));
                            self.fused[j] = Some((lead, chars));
                            chars += size(j);
                            seen |= vis;
                        }
                        self.fuse_groups.insert(lead, bases);
                    }
                    k = e + 1;
                } else {
                    k += 1;
                }
            }
            self.fuse_tables = tbl_text;
        }
        let n = self.doc.paras.len();
        self.marker_room = self.markers.as_mut().map(|m| m.measure(ui, wrap, n)).unwrap_or_default();
        let mut y = 0.0;
        for (i, p) in self.doc.paras.iter().enumerate() {
            let notes = (fns, ens);
            self.notes_before.push(notes);
            p.each_run(|r| {
                if let Some(n) = &r.note {
                    if n.endnote {
                        ens += 1;
                    } else {
                        fns += 1;
                    }
                }
            });
            // The room its notes' numbers take depends on what they are.
            let notes = if notes == (fns, ens) { (0, 0) } else { notes };
            let number = numbers[i].as_ref().map(|(t, _)| t.clone());
            let zs = p.zone.is_some() && (i == 0 || self.doc.paras[i - 1].zone != p.zone);
            let member_of = self.fused[i].map(|(l, _)| l);
            let rev = match self.fuse_groups.get(&i) {
                Some(ms) => {
                    use std::hash::{Hash, Hasher};
                    let mut h = std::collections::hash_map::DefaultHasher::new();
                    for &(m, _) in ms {
                        (m, self.doc.paras[m].rev, &unread[m]).hash(&mut h);
                    }
                    h.finish()
                }
                None => p.rev,
            };
            // The desktop's 12 px editor padding, then CSS-style collapsed margins.
            let gap = if i == 0 { 12.0 * display.zoom + display.space_above(p.kind) } else { para_gap(display, &self.doc.paras[i - 1], p, places[i - 1], places[i]) }
                + if zs { 4.0 * display.zoom } else { 0.0 }
                + self.marker_room.get(i).copied().unwrap_or(0.0)
                + self.hat_gap(i);
            let fresh = matches!(&self.layouts[i], Some(l) if l.rev == rev && l.key == key && l.number == number && l.zone_start == zs && l.unread == unread[i] && l.ind == self.num_indent[i] && l.place == places[i] && l.gap == gap && l.notes == notes);
            if !fresh {
                let w = (wrap - indent_px(p, display) - self.num_indent[i]).max(80.0);
                let (job, hid) = self.galley_job(i, display, w, numbers[i].as_ref().map(|(t, b)| (t.as_str(), *b)), places[i], &|k| &unread[k]);
                let prefix = number.as_ref().map(|t| t.chars().count() + 1).unwrap_or(0);
                let galley = ui.fonts(|f| crate::display::lay_out(job, &|j| f.layout_job_uncached(j).into()));
                let (zone_start, above) = (zs, gap);
                let pad = match p.kind {
                    // `.pmd-pocket`: 8 px padding inside a 3 px border, above and below.
                    Kind::Pocket => 22.0 * display.zoom,
                    Kind::Raw => 12.0 * display.zoom,
                    _ => 0.0,
                };
                // Read mode: a paragraph with nothing read aloud takes no room.
                let collapsed = !zone_start && hid.as_ref().is_some_and(|h| matches!(p.kind, Kind::Normal | Kind::Undertag) && h.iter().all(|x| *x));
                let collapsed = collapsed || member_of.is_some_and(|l| l != i);
                let (above, pad) = if collapsed { (0.0, 0.0) } else { (above, pad) };
                // A table is a grid of cells in the page.
                let mut body_h = galley.size().y;
                if p.kind == Kind::Raw && !p.table.is_empty() {
                    if let Some(g) = p.grid.as_deref() {
                        let tl = build_table_layout(ui, display, g, w);
                        body_h = tl.height;
                        self.tbl_layouts.insert(p.rev, Arc::new(tl));
                    }
                }
                let height = if collapsed { 0.0 } else { above + body_h + pad };
                let (size, halign) = (galley.size(), galley.job.halign);
                let rows = galley.rows.iter().map(|r| r.size.y).collect();
                let kept = std::sync::OnceLock::new();
                if keep > 0 {
                    keep -= 1;
                    let _ = kept.set(galley);
                }
                self.layouts[i] = Some(Layout {
                    rev,
                    key,
                    number,
                    prefix,
                    zone_start,
                    unread: std::mem::take(&mut unread[i]),
                    galley: kept,
                    size,
                    halign,
                    rows,
                    w,
                    number_bold: numbers[i].as_ref().is_some_and(|n| n.1),
                    place: places[i],
                    gap,
                    notes,
                    above,
                    height,
                    ind: self.num_indent[i],
                });
            }
            self.tops.push(y);
            y += self.layouts[i].as_ref().unwrap().height;
        }
        self.tops.push(y);
        if self.tbl_layouts.len() > 64 {
            let live: std::collections::HashSet<u64> = self.doc.paras.iter().map(|p| p.rev).collect();
            self.tbl_layouts.retain(|r, _| live.contains(r));
        }
    }

    /// What to lay out for paragraph `i` (with its group, where read mode
    /// flows a card into one), and which runs read mode hides.
    fn galley_job<'a>(&'a self, i: usize, display: &Display, w: f32, number: Option<(&str, bool)>, place: crate::display::Place, unread: &dyn Fn(usize) -> &'a [(usize, usize)]) -> (egui::text::LayoutJob, Option<Vec<bool>>) {
        let p = &self.doc.paras[i];
        display.notes_before.0.set(self.notes_before.get(i).copied().unwrap_or_default());
        if let Some(ms) = self.fuse_groups.get(&i) {
            let (sp, h, f) = self.fuse_para(p, ms, &display.read, unread, display.mark_unread);
            let faded = if display.marker_pill { f } else { Vec::new() };
            let job = display.layout_job_numbered(&sp, w, self.read_mode, Some(&h), &faded, number, place);
            return (job, Some(h));
        }
        let red;
        let shown = if unread(i).is_empty() || !display.mark_unread {
            p
        } else {
            red = redden(p, unread(i));
            &red
        };
        let hid = self.read_mode.then(|| cardmirror_core::readmode::hidden_runs(&self.doc.paras, i, &display.read));
        let faded = if display.marker_pill { runs_in(p, unread(i)) } else { Vec::new() };
        let mut job = display.layout_job_numbered(shown, w, self.read_mode, hid.as_deref(), &faded, number, place);
        self.open_lines(i, display, &mut job);
        (job, hid)
    }

    /// Paragraph `i`'s laid-out text: kept while it is near the view, laid out
    /// again when it isn't. Call after `ensure_layouts`.
    fn galley(&self, i: usize) -> Arc<Galley> {
        let l = self.layouts[i].as_ref().unwrap();
        l.galley
            .get_or_init(|| {
                let (_, display, ctx) = self.lay_with.as_ref().unwrap();
                let unread = |k: usize| self.layouts.get(k).and_then(|l| l.as_ref()).map_or(&[][..], |l| &l.unread[..]);
                let (job, _) = self.galley_job(i, display, l.w, l.number.as_deref().map(|t| (t, l.number_bold)), l.place, &unread);
                ctx.fonts(|f| crate::display::lay_out(job, &|j| f.layout_job(j)))
            })
            .clone()
    }

    /// Drop the laid-out text of every paragraph outside `first..=last`, but
    /// for the cursor's.
    fn trim_galleys(&mut self, first: usize, last: usize) {
        let caret = self.lead(self.sel.head.para);
        // Read mode can flow the first one into a paragraph above it.
        let first = self.lead(first);
        for (i, l) in self.layouts.iter_mut().enumerate() {
            if let Some(l) = l.as_mut().filter(|_| (i < first || i > last) && i != caret) {
                l.galley.take();
            }
        }
    }

    /// The table cell under a point in content coordinates: (paragraph, row, column).
    fn table_cell_at(&self, pt: Pos2, display: &Display) -> Option<(usize, usize, usize)> {
        let i = self.para_at_y(pt.y);
        let p = &self.doc.paras[i];
        if p.kind != Kind::Raw || p.table.is_empty() || self.fused[i].is_some() {
            return None;
        }
        let tl = self.tbl_layouts.get(&p.rev)?;
        let rel = pt - self.text_origin(i, display);
        tl.cells.iter().find(|c| c.rect.contains(rel.to_pos2())).map(|c| (i, c.r, c.c))
    }

    /// The flowed paragraph for a fused group (its first paragraph's properties,
    /// every member's runs, a space between those with something to read) and
    /// its hidden flags.
    fn fuse_para<'a>(&'a self, lead: &Para, members: &[(usize, usize)], o: &cardmirror_core::readmode::ReadOpts, unread: &dyn Fn(usize) -> &'a [(usize, usize)], red_on: bool) -> (Para, Vec<bool>, Vec<bool>) {
        let mut sp = lead.clone();
        sp.runs.clear();
        let mut hid = Vec::new();
        let mut fade = Vec::new();
        let mut seen = false;
        for &(k, _) in members {
            // An edit this frame can have taken it out already.
            if k >= self.doc.paras.len() {
                continue;
            }
            if let Some(t) = self.fuse_tables.get(&k) {
                if !t.is_empty() {
                    if seen {
                        sp.runs.push(cardmirror_core::Run { text: " ".into(), marks: cardmirror_core::Marks::default(), image: None, note: None });
                        hid.push(false);
                    }
                    let marks = cardmirror_core::Marks { highlight: Some("yellow".into()), ..Default::default() };
                    sp.runs.push(cardmirror_core::Run { text: t.clone(), marks, image: None, note: None });
                    hid.push(false);
                    seen = true;
                }
                continue;
            }
            let h = cardmirror_core::readmode::hidden_runs(&self.doc.paras, k, o);
            let vis = h.iter().any(|x| !x);
            if seen && vis {
                sp.runs.push(cardmirror_core::Run { text: " ".into(), marks: cardmirror_core::Marks::default(), image: None, note: None });
                hid.push(false);
            }
            // Text after the reading marker turns red here too.
            let red;
            let src = if unread(k).is_empty() || !red_on {
                &self.doc.paras[k]
            } else {
                red = redden(&self.doc.paras[k], unread(k));
                &red
            };
            fade.resize(sp.runs.len(), false);
            fade.extend(runs_in(&self.doc.paras[k], unread(k)));
            for (r, hh) in src.runs.iter().zip(h) {
                sp.runs.push(r.clone());
                hid.push(hh);
            }
            seen |= vis;
        }
        (sp, hid, fade)
    }

    /// The paragraph that owns the galley paragraph `i` is drawn in.
    fn lead(&self, i: usize) -> usize {
        self.fused.get(i).copied().flatten().map_or(i, |(l, _)| l)
    }

    /// Owning paragraph and char index in its galley for a document position.
    fn loc(&self, p: Pos) -> (usize, usize) {
        match self.fused.get(p.para).copied().flatten() {
            Some((l, b)) => (l, b + p.offset),
            None => (p.para, p.offset + self.prefix(p.para)),
        }
    }

    /// The document position at char `idx` of paragraph `l`'s galley.
    fn pos_in(&self, l: usize, idx: usize) -> Pos {
        if let Some(ms) = self.fuse_groups.get(&l) {
            let &(k, b) = ms.iter().rev().find(|(_, b)| *b <= idx).unwrap_or(&ms[0]);
            return Pos::new(k, idx.saturating_sub(b).min(self.doc.paras[k].len()));
        }
        Pos::new(l, idx.saturating_sub(self.prefix(l)).min(self.doc.paras[l].len()))
    }

    /// The last paragraph drawn in paragraph `l`'s galley.
    fn group_end(&self, l: usize) -> usize {
        self.fuse_groups.get(&l).and_then(|m| m.last()).map_or(l, |m| m.0)
    }

    fn para_at_y(&self, y: f32) -> usize {
        let n = self.doc.paras.len();
        let mut i = match self.tops[..n].binary_search_by(|t| t.partial_cmp(&y).unwrap()) {
            Ok(i) => i,
            Err(i) => i.saturating_sub(1),
        }
        .min(n - 1);
        // Paragraphs read mode collapsed share a top with the next one: take the last.
        while i + 1 < n && self.tops[i + 1] <= self.tops[i] {
            i += 1;
        }
        i
    }

    /// Text origin of paragraph `i`, in content coordinates.
    fn text_origin(&self, i: usize, display: &Display) -> Pos2 {
        let i = self.lead(i);
        let l = self.layouts[i].as_ref().unwrap();
        let pad_top = match self.doc.paras[i].kind {
            Kind::Pocket => 11.0 * display.zoom,
            Kind::Raw => 6.0 * display.zoom,
            _ => 0.0,
        };
        // Centered / right-aligned galleys are laid out around x = 0 / x = wrap.
        let ind = (indent_px(&self.doc.paras[i], display) + self.num_indent.get(i).copied().unwrap_or(0.0));
        let shift = match l.halign {
            egui::Align::Center => (self.wrap - ind) / 2.0,
            egui::Align::Max => self.wrap - ind,
            _ => 0.0,
        };
        Pos2::new(self.text_left + ind + shift, self.tops[i] + l.above + pad_top)
    }

    /// Chars of card-number prefix laid out before paragraph `i`'s text.
    fn prefix(&self, i: usize) -> usize {
        self.layouts.get(i).and_then(|l| l.as_ref()).map_or(0, |l| l.prefix)
    }

    /// The document position under a screen point (for dropping text here).
    pub fn pos_at_screen(&self, pt: Pos2, display: &Display) -> Pos {
        self.pos_from_point((pt - self.draw_origin).to_pos2(), display)
    }

    /// Drop dragged text at `at`. `source` is this editor's own selection to
    /// move (None: a copy, or the text came from another document).
    pub fn drop_text(&mut self, at: Pos, clip: &RichClipboard, move_from: Option<(Pos, Pos)>) {
        if self.locked() || clip.paras.is_empty() {
            return;
        }
        let mut at = at;
        self.checkpoint(EditKind::Other);
        if let Some((from, to)) = move_from {
            let inside = (at.para, at.offset) >= (from.para, from.offset) && (at.para, at.offset) <= (to.para, to.offset);
            if inside {
                return;
            }
            // Delete the original first; where the drop lands moves up if it came after.
            if (at.para, at.offset) > (to.para, to.offset) {
                at = if at.para == to.para { Pos::new(from.para, from.offset + at.offset - to.offset) } else { Pos::new(at.para - (to.para - from.para), at.offset) };
            }
            self.doc.delete(from, to);
        }
        let mut paras = clip.paras.clone();
        self.doc.adopt_pasted_threads(&mut paras, &clip.threads);
        let end = self.doc.insert_slice(at, &paras);
        self.sel = Selection { anchor: at, head: end };
        self.moved();
    }

    /// Remove the selected text after it was dragged into another document.
    pub fn remove_dragged(&mut self) {
        if self.locked() || self.sel.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        self.remove_selection();
        self.moved();
    }

    fn pos_from_point(&self, pt: Pos2, display: &Display) -> Pos {
        let i = self.para_at_y(pt.y);
        let o = self.text_origin(i, display);
        if self.doc.paras[i].kind == Kind::Raw {
            return Pos::new(i, 0);
        }
        let g = self.galley(i);
        let c = g.cursor_from_pos(pt - o);
        self.off_emoji(self.pos_in(i, c.index))
    }

    /// `p`, or the end of the emoji it is inside.
    /// The mouse is selecting text here.
    pub fn drag_selecting(&self, ctx: &egui::Context) -> bool {
        self.drag_from.is_some() && self.text_drag.is_none() && self.disc_drag.is_none() && ctx.input(|i| i.pointer.primary_down()) && ctx.is_being_dragged(self.id)
    }

    fn off_emoji(&self, p: Pos) -> Pos {
        self.joined_emoji(p.para).into_iter().find(|&(a, b)| a < p.offset && p.offset < b).map_or(p, |(_, b)| Pos::new(p.para, b))
    }

    /// Cursor rectangle in content coordinates.
    fn cursor_rect(&self, p: Pos, display: &Display) -> Rect {
        let (li, ci) = self.loc(p);
        let o = self.text_origin(li, display);
        if self.doc.paras[p.para].kind == Kind::Raw {
            return Rect::from_min_size(o, Vec2::new(1.0, self.layouts[li].as_ref().unwrap().size.y));
        }
        caret_rect(&self.galley(li), CCursor::new(ci)).translate(o.to_vec2())
    }

    // ---------- the widget ----------

    pub fn ui(&mut self, ui: &mut Ui, display: &Display, clipboard: &mut RichClipboard) {
        let bare;
        let display = if self.read_mode && display.hide_read_boxes && display.typo.emphasis_box {
            let mut d = display.clone();
            d.typo.emphasis_box = false;
            bare = d;
            &bare
        } else {
            display
        };
        self.shadow_follow_selection(display);
        if self.reader_view {
            self.reader_ui(ui, display, clipboard);
            return;
        }
        let pal = display.palette();
        let avail = ui.available_width();
        // The desktop's text column fills the pane with 20 px either side,
        // unless the user capped it.
        let page_w = display.text_cap().min(avail - 40.0).max(200.0);
        let wrap = page_w;
        self.wrap = wrap;
        self.ensure_layouts(ui, display, wrap);
        self.refresh_find();
        let total_h = *self.tops.last().unwrap_or(&0.0) + self.marker_room.last().copied().unwrap_or(0.0) + self.runway.max(200.0);

        let mut scroll = egui::ScrollArea::vertical().id_salt(self.id.with("scroll")).auto_shrink([false, false]).drag_to_scroll(false);
        if let Some(p) = self.scroll_to_para.take() {
            if p < self.tops.len() {
                scroll = scroll.vertical_scroll_offset((self.tops[p] - 8.0).max(0.0));
            }
        }
        if let Some(f) = self.scroll_frac.take() {
            scroll = scroll.vertical_scroll_offset(f * (total_h - ui.available_height()).max(0.0));
        }
        if let Some(o) = self.reveal_offset(ui.available_height()) {
            scroll = scroll.vertical_scroll_offset(o.min((total_h - ui.available_height()).max(0.0)));
        }
        let nudge = std::mem::take(&mut self.nudge);
        if nudge != 0.0 {
            scroll = scroll.vertical_scroll_offset((self.last_scroll_top + nudge).clamp(0.0, (total_h - ui.available_height()).max(0.0)));
        }
        if let Some(o) = self.still_offset(display) {
            scroll = scroll.vertical_scroll_offset(o.max(0.0));
        }
        if self.auto_scroll.is_some() {
            if let Some(o) = self.auto_scroll_offset(ui, display, total_h) {
                scroll = scroll.vertical_scroll_offset(o.max(0.0));
            }
            ui.ctx().request_repaint();
        }

        if self.follow.is_some() {
            if let Some(o) = self.follow_offset(ui, display) {
                scroll = scroll.vertical_scroll_offset(o.clamp(0.0, (total_h - ui.available_height()).max(0.0)));
            }
        }

        scroll.show_viewport(ui, |ui, viewport| {
            self.viewport_h = viewport.height();
            self.last_scroll_top = viewport.min.y;
            // A wheel, a click or a scrolling key hands control back.
            if self.auto_scroll.is_some() {
                let wheel = ui.rect_contains_pointer(ui.clip_rect()) && ui.input(|i| i.raw_scroll_delta.y != 0.0);
                let click = ui.rect_contains_pointer(ui.clip_rect()) && ui.input(|i| i.pointer.any_pressed());
                let key = ui.input(|i| {
                    i.events.iter().any(|e| matches!(e, Event::Key { key: Key::Escape | Key::PageUp | Key::PageDown | Key::Home | Key::End | Key::ArrowUp | Key::ArrowDown, pressed: true, modifiers, .. } if !modifiers.command && !modifiers.alt))
                });
                if wheel || click || key {
                    self.auto_scroll = None;
                }
            }
            let (_, rect) = ui.allocate_space(Vec2::new(avail, total_h));
            // One widget id for clicks and keyboard focus, so a click focuses it.
            let resp = ui.interact(rect, self.id, Sense::click_and_drag());
            let origin = rect.min;
            self.text_left = 20.0 + (avail - 40.0 - page_w).max(0.0) * display.text_side();
            let painter = ui.painter_at(ui.clip_rect());

            let has_focus = ui.memory(|m| m.has_focus(self.id));
            if let Some(ce) = self.cell_edit.as_mut().filter(|_| self.request_focus && !resp.clicked() && !resp.drag_started()) {
                ce.focus = true;
                self.request_focus = false;
            }
            if resp.clicked() || resp.drag_started() || self.request_focus {
                ui.memory_mut(|m| m.request_focus(self.id));
                self.request_focus = false;
            }
            ui.memory_mut(|m| {
                m.set_focus_lock_filter(
                    self.id,
                    EventFilter { tab: true, horizontal_arrows: true, vertical_arrows: true, escape: self.cells_selected().is_some() },
                )
            });

            // ---- mouse ----
            // A click in a table cell types in that cell (a covered one edits
            // the cell that spans it).
            let lifting = self.pickup(ui, &resp, origin, display);
            let in_table = lifting || self.cell_mouse(ui, &resp, origin, display);
            if (resp.clicked() || resp.drag_started()) && !in_table {
                self.cell_edit = None;
                self.cell_sel = None;
            }
            if resp.clicked() && !in_table && !self.locked() && !ui.input(|i| i.modifiers.command || i.modifiers.shift) {
                if let Some(pt) = resp.interact_pointer_pos() {
                    if let Some((i, r, c)) = self.table_cell_at((pt - origin).to_pos2(), display) {
                        self.enter_cell(i, r, c);
                        if let Some(ce) = &mut self.cell_edit {
                            ce.click = Some(pt);
                        }
                    }
                }
            }
            // With a span open in hover select, a click is only a bumped
            // button; a drag selects as usual.
            let bumped = self.pick_open && !resp.drag_started();
            if self.pick_open && resp.drag_started() {
                self.pick_open = false;
                self.pick_dragged = true;
                self.sel = Selection::caret(self.sel.from());
            }
            let mut return_disc = false;
            if let Some(pointer) = resp.interact_pointer_pos().filter(|_| !in_table && !bumped) {
                let local = (pointer - origin).to_pos2();
                let p = self.pos_from_point(local, display);
                let shift = ui.input(|i| i.modifiers.shift);
                if resp.drag_started() || resp.clicked() {
                    let now = Instant::now();
                    let count = match self.last_click {
                        Some((t, lp, c)) if now - t < Duration::from_millis(450) && lp.para == p.para => c % 3 + 1,
                        _ => 1,
                    };
                    if resp.drag_started() {
                        self.drag_shift = shift;
                        self.drag_from = (!shift).then_some((p, 0));
                    }
                    // Ctrl/Cmd: add to a selection of separate pieces
                    // (`beginDiscontinuousSelect`). A link still opens.
                    let disc = ui.input(|i| i.modifiers.command && !i.modifiers.shift && !i.modifiers.alt) && !(resp.clicked() && self.link_at(p).is_some());
                    if disc {
                        let base: Vec<(Pos, Pos)> = if !self.shadow.matches.is_empty() {
                            self.shadow.matches.clone()
                        } else if !self.sel.is_empty() {
                            vec![(self.sel.from(), self.sel.to())]
                        } else {
                            Vec::new()
                        };
                        self.last_click = Some((now, p, if resp.drag_started() { 1 } else { count }));
                        if resp.drag_started() {
                            if !base.is_empty() {
                                self.set_pieces(base.clone(), None);
                            }
                            self.disc_drag = Some((p, 1, base));
                        } else {
                            self.disc_click(p, count, base);
                        }
                        self.typing_marks = None;
                        self.goal_x = None;
                        return_disc = true;
                    }
                    // A picture is selected by a click, and carried by a drag.
                    let pic = (!shift && !return_disc).then(|| ui.input(|i| i.pointer.press_origin()).or(resp.interact_pointer_pos()).and_then(|o| self.picture_under(o))).flatten();
                    if let Some(at) = pic {
                        self.pick(at);
                        self.last_click = None;
                        if resp.drag_started() && !self.locked() {
                            self.text_drag = self.copy();
                        }
                    }
                    // Pressing inside the selection and dragging carries the text.
                    let inside = resp.drag_started()
                        && self.opts.drag_rearrange
                        && !shift
                        && !self.sel.is_empty()
                        && !self.locked()
                        && ui.input(|i| i.pointer.press_origin()).is_some_and(|o| {
                            let q = self.pos_from_point((o - origin).to_pos2(), display);
                            let (a, b) = (self.sel.from(), self.sel.to());
                            (q.para, q.offset) >= (a.para, a.offset) && (q.para, q.offset) <= (b.para, b.offset)
                        });
                    if pic.is_some() {
                        return_disc = true;
                    } else if inside && !return_disc {
                        self.text_drag = self.copy();
                        return_disc = self.text_drag.is_some();
                    }
                    if return_disc {
                    } else if resp.drag_started() || count == 1 {
                        if shift {
                            self.sel.head = p;
                        } else {
                            self.sel = Selection::caret(p);
                        }
                    }
                    if pic.is_none() && (resp.clicked() || resp.drag_started()) {
                        self.last_click = Some((now, p, if resp.drag_started() { 1 } else { count }));
                    }
                    if pic.is_some() {
                    } else if resp.clicked() && count == 2 {
                        // The desktop's word: apostrophes belong to it.
                        let (a, b) = self.doc.word_range(p).unwrap_or_else(|| self.doc.word_at(p));
                        self.sel = Selection { anchor: a, head: b };
                    } else if resp.clicked() && count == 3 {
                        self.sel = Selection { anchor: Pos::new(p.para, 0), head: Pos::new(p.para, self.doc.paras[p.para].len()) };
                    }
                    if resp.clicked() && count >= 2 && !shift && pic.is_none() {
                        self.paint_stroke = Some(strip_key_held(ui));
                    }
                    self.typing_marks = None;
                    self.goal_x = None;
                } else if let Some((start, count, _)) = self.disc_drag.clone().filter(|_| resp.dragged()) {
                    self.shadow.pending = Some(self.disc_range(start, Some(p), count));
                    if resp.drag_stopped() {
                        let (_, _, mut base) = self.disc_drag.take().unwrap();
                        base.push(self.disc_range(start, Some(p), count));
                        self.set_pieces(base, None);
                    }
                } else if self.text_drag.is_some() {
                    ui.ctx().set_cursor_icon(egui::CursorIcon::Grabbing);
                } else if resp.dragged() {
                    self.sel.head = p;
                    // Word-style: once the drag leaves its first word it takes
                    // whole words, moving away; coming back is exact.
                    if let Some((a0, _)) = self.drag_from.filter(|_| self.drag_exact) {
                        self.sel.anchor = a0;
                    } else if let Some((a0, far)) = self.drag_from.filter(|_| self.opts.drag_whole_words) {
                        let dist = self.char_dist(a0, p);
                        let (wa, wb) = self.doc.word_range(a0).unwrap_or_else(|| self.doc.word_at(a0));
                        let outside = (p.para, p.offset) < (wa.para, wa.offset) || (p.para, p.offset) > (wb.para, wb.offset);
                        if outside && dist >= far {
                            let (pa, pb) = self.doc.word_range(p).unwrap_or_else(|| self.doc.word_at(p));
                            if (p.para, p.offset) > (a0.para, a0.offset) {
                                self.sel = Selection { anchor: wa, head: pb };
                            } else {
                                self.sel = Selection { anchor: wb, head: pa };
                            }
                        } else if outside {
                            self.sel.anchor = if (p.para, p.offset) > (a0.para, a0.offset) { wa } else { wb };
                        } else {
                            self.sel.anchor = a0;
                        }
                        self.drag_from = Some((a0, far.max(dist)));
                    }
                    if resp.drag_stopped() && !self.drag_shift {
                        self.paint_stroke = Some(strip_key_held(ui));
                    }
                    // Auto-scroll while dragging near the edges.
                    if pointer.y < viewport.min.y + origin.y + 20.0 || pointer.y > ui.clip_rect().max.y - 20.0 {
                        ui.scroll_to_rect(Rect::from_center_size(pointer, Vec2::splat(40.0)), None);
                    }
                }
                // Ctrl/Cmd-click on a link follows it.
                if resp.clicked() && ui.input(|i| i.modifiers.command) && !return_disc {
                    if let Some(href) = self.link_at(p) {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(href));
                    }
                }
            }
            // A click that lands inside a pill's hidden text goes after it.
            if resp.clicked() && self.sel.is_empty() && !bumped {
                let h = self.sel.head;
                if let Some((_, b)) = self.mark_at(h).filter(|&(a, b)| a < h.offset && h.offset < b) {
                    self.sel = Selection::caret(Pos::new(h.para, b));
                }
            }
            self.draw_origin = origin;
            self.drawn = Some((ui.clip_rect().intersect(rect), ui.ctx().cumulative_pass_nr()));
            // A text drag ends: hand it to the app, which knows what is under the pointer.
            if resp.drag_stopped() {
                if let Some(clip) = self.text_drag.take() {
                    // Ctrl copies; Option (or ⌘) on a Mac.
                    let (ptr, copy) = ui.input(|i| (i.pointer.latest_pos().or(i.pointer.interact_pos()), i.modifiers.command || cfg!(target_os = "macos") && i.modifiers.alt));
                    if let Some(pointer) = ptr {
                        self.drop_out = Some(TextDrop { clip, copy, pointer });
                    }
                    return_disc = true;
                }
            }
            // A drag ends on a frame with no pointer position: check here.
            if resp.drag_stopped() {
                if let Some((start, count, mut base)) = self.disc_drag.take() {
                    let end = self.shadow.pending.map(|(a, b)| if a == start { b } else { a });
                    base.push(self.disc_range(start, end, count));
                    self.set_pieces(base, None);
                    return_disc = true;
                }
            }
            if resp.drag_stopped() && !self.drag_shift && self.paint_stroke.is_none() && !return_disc && !lifting {
                self.paint_stroke = Some(strip_key_held(ui));
            }
            if resp.hovered() && !lifting {
                ui.ctx().set_cursor_icon(egui::CursorIcon::Text);
            }
            // Right-click on a flagged word: suggestions, Add to Dictionary, Ignore.
            if resp.secondary_clicked() {
                self.spell_hit = None;
                self.image_hit = None;
                self.cite_hit = None;
                self.link_hit = None;
                if let Some(pointer) = resp.interact_pointer_pos() {
                    let p = self.pos_from_point((pointer - origin).to_pos2(), display);
                    // The caret goes where the click was, unless that is selected.
                    if (p < self.sel.from() || p > self.sel.to() || self.sel.is_empty()) && !self.shadow.is_active() {
                        self.sel = Selection::caret(p);
                        self.typing_marks = None;
                        self.goal_x = None;
                    }
                    self.link_hit = self.link_at(p).and_then(|_| self.link_run(p)).map(|(a, b, href)| (p.para, a, b, href));
                    self.image_hit = self.image_near(p);
                    self.cite_hit = self.cite_author_at(p);
                    if self.spell.is_some() && !self.read_mode {
                        if let Some(&(a, b)) = self.misspellings(p.para).iter().find(|(a, b)| *a <= p.offset && p.offset <= *b) {
                            let word: String = self.doc.paras[p.para].text().chars().skip(a).take(b - a).collect();
                            let word = cardmirror_core::spell::fold_apostrophes(&word);
                            let sugg = self.spell.as_ref().unwrap().lock().unwrap().suggest(&word);
                            self.spell_hit = Some((p.para, a, b, word, sugg));
                        }
                    }
                }
            }
            if let (Some(at), None) = (self.image_hit, &self.spell_hit) {
                crate::chrome::context_menu(&resp, |ui| {
                    for (act, label) in [(ImageAct::EditAlt, "Edit alt text\u{2026}"), (ImageAct::AltAi, "Generate alt text from image (AI)"), (ImageAct::TableAi, "Generate table from image (AI)")] {
                        if ui.button(label).clicked() {
                            self.image_request = Some((act, at));
                            self.image_hit = None;
                            ui.close();
                        }
                    }
                });
            }
            if self.spell_hit.is_some() {
                crate::chrome::context_menu(&resp, |ui| {
                    let Some((k, a, b, word, sugg)) = self.spell_hit.clone() else {
                        ui.close();
                        return;
                    };
                    if sugg.is_empty() {
                        ui.add_enabled(false, egui::Button::new("No suggestions"));
                    }
                    for s in &sugg {
                        if ui.button(s).clicked() {
                            self.replace_word(k, a, b, s);
                            self.spell_hit = None;
                            ui.close();
                        }
                    }
                    ui.separator();
                    if ui.button("Add to Dictionary").clicked() {
                        if let Some(sp) = &self.spell {
                            sp.lock().unwrap().add(&word);
                        }
                        self.spell_added.push(word.clone());
                        self.spell_hit = None;
                        ui.close();
                    }
                    if ui.button("Ignore").clicked() {
                        if let Some(sp) = &self.spell {
                            sp.lock().unwrap().ignore(&word);
                        }
                        self.spell_hit = None;
                        ui.close();
                    }
                });
            }

            // A link: open, copy, change or remove it.
            if let (Some((k, a, b, href)), None, None) = (self.link_hit.clone(), &self.spell_hit, self.image_hit) {
                let locked = self.locked();
                crate::chrome::context_menu(&resp, |ui| {
                    if crate::chrome::menu_item(ui, "Open Link", "", true).clicked() {
                        ui.ctx().open_url(egui::OpenUrl::new_tab(&href));
                        ui.close();
                    }
                    if crate::chrome::menu_item(ui, "Copy Link Address", "", true).clicked() {
                        ui.ctx().copy_text(href.clone());
                        self.last_message = Some("Link copied.".into());
                        ui.close();
                    }
                    if crate::chrome::menu_item(ui, "Edit Link\u{2026}", "", !locked).clicked() {
                        let (from, to) = (Pos::new(k, a), Pos::new(k, b));
                        self.link_request = Some(LinkRequest { edit: true, from, to, text: String::new(), href: href.clone() });
                        ui.close();
                    }
                    if crate::chrome::menu_item(ui, "Remove Link", "", !locked).clicked() {
                        self.set_link(Pos::new(k, a), Pos::new(k, b), "");
                        ui.close();
                    }
                });
            }

            // Anywhere else: Cut, Copy, Paste, and a cite's author.
            if self.spell_hit.is_none() && self.image_hit.is_none() && self.link_hit.is_none() {
                let (empty, locked) = (self.sel.is_empty(), self.locked());
                let mac = cfg!(target_os = "macos");
                let key = |k: &str| if mac { format!("\u{2318}{k}") } else { format!("Ctrl+{k}") };
                let cite = self.cite_hit.clone();
                let mut act = None;
                crate::chrome::context_menu(&resp, |ui| {
                    for (k, label, hint, on) in [(0, "Cut", "X", !empty && !locked), (1, "Copy", "C", !empty), (2, "Paste", "V", !locked)] {
                        if crate::chrome::menu_item(ui, label, &key(hint), on).clicked() {
                            act = Some(k);
                        }
                    }
                    if let Some(who) = &cite {
                        ui.separator();
                        if crate::chrome::menu_item(ui, &format!("Search Cards by {}", crate::palette::display_name(std::slice::from_ref(who))), "", true).clicked() {
                            act = Some(3);
                        }
                    }
                    if act.is_some() {
                        ui.close();
                    }
                });
                match act {
                    Some(k @ (0 | 1)) => {
                        let html = self.selection_html(display);
                        if let Some(mut c) = if k == 0 { self.cut() } else { self.copy() } {
                            c.html = Some(html);
                            crate::clip::publish(ui.ctx(), &c, display);
                            *clipboard = c;
                        }
                    }
                    Some(2) => {
                        self.request_focus = true;
                        // The window's own paste only knows about text.
                        if self.cell_edit.is_none() && !crate::testdrive::on() && arboard::Clipboard::new().is_ok_and(|mut c| c.get_text().is_err()) {
                            let rich = clipboard.clone();
                            self.paste("", Some(&rich));
                        } else {
                            ui.ctx().send_viewport_cmd(egui::ViewportCommand::RequestPaste);
                        }
                    }
                    Some(_) => self.search_request = cite.map(|who| format!("e a {who}")),
                    None => {}
                }
            }

            // ---- keyboard ----
            if has_focus {
                self.handle_keys(ui, display, clipboard);
            }

            // Layout may be stale after edits; refresh before painting.
            self.ensure_layouts(ui, display, wrap);
            if self.repair.is_some() {
                self.repair_rescan();
            }
            let repair_green = egui::Color32::from_rgb(0x2E, 0xA0, 0x43);
            if let Some(h) = self.repair_head() {
                // A green box around the card being repaired.
                let end = self.doc.card_range(h).end;
                let (top, bot) = (self.tops[h], self.tops.get(end).copied().unwrap_or(total_h));
                let r = Rect::from_min_max(Pos2::new(self.text_left - 8.0, top - 2.0), Pos2::new(self.text_left + wrap + 8.0, bot + 2.0)).translate(origin.to_vec2());
                painter.rect_stroke(r, 4.0, Stroke::new(2.0_f32, repair_green), egui::StrokeKind::Outside);
                // Paragraphs marked to indent on exit: a thick bar in the margin.
                for &d in &self.repair.as_ref().unwrap().designated {
                    if d + 1 < self.tops.len() {
                        let bar = Rect::from_min_max(Pos2::new(self.text_left - 16.0, self.tops[d]), Pos2::new(self.text_left - 11.0, self.tops[d + 1])).translate(origin.to_vec2());
                        painter.rect_filled(bar, 1.0, repair_green);
                    }
                }
            }

            // The reading line: a third of the way down, easing in from the top.
            {
                let st = viewport.min.y;
                let y = st + 6.0 + (viewport.height() / 3.0).min(st);
                let p = self.pos_from_point(Pos2::new(self.text_left + wrap / 2.0, y), display);
                self.reading_pos = p;
            }
            // The reading-position marker: a blue bar in the margin that glides
            // toward where the clock says the reader should be.
            self.pace_pos = None;
            if let Some((secs, reader, lay)) = self.pace.clone() {
                let table = self.read_table();
                if let Some(p) = table.pos_at_seconds(&self.doc, secs, &reader, lay) {
                    let total = cardmirror_core::readtime::read_seconds(table.whole(), &reader, lay).unwrap_or(0.0);
                    self.pace_pos = Some((p, secs >= total - 0.01));
                    let r = self.cursor_rect(p, display);
                    let target = r.center().y;
                    let dt = ui.input(|i| i.stable_dt).min(0.1);
                    let shown = match self.pace_shown_y {
                        Some(y) => {
                            let step = (target - y) * (1.0 - (-dt / 0.12).exp());
                            y + step.clamp(-1400.0 * dt, 1400.0 * dt)
                        }
                        None => target,
                    };
                    self.pace_shown_y = Some(shown);
                    let bar = Rect::from_center_size(Pos2::new(self.text_left - 22.0, shown), Vec2::new(5.0, 40.0)).translate(origin.to_vec2());
                    painter.rect_filled(bar, 2.0, egui::Color32::from_rgb(0x2F, 0x6F, 0xEB));
                    if (shown - target).abs() > 0.5 {
                        ui.ctx().request_repaint();
                    }
                }
            } else {
                self.pace_shown_y = None;
            }

            // ---- paint ----
            let vis_top = viewport.min.y;
            let vis_bot = viewport.max.y;
            let first = self.para_at_y(vis_top);
            self.top_para = first;
            let (sf, st) = (self.sel.from(), self.sel.to());
            let picked = self.picked();
            self.pics.clear();
            self.paint_markers(&painter, origin, ui.input(|i| i.time));
            self.paint_rails(ui, &painter, origin, display, first, vis_bot);
            let mut i = first;
            while i < self.doc.paras.len() && self.tops[i] <= vis_bot {
                let p = &self.doc.paras[i];
                let l = self.layouts[i].as_ref().unwrap();
                // A paragraph flowed into its card's galley draws there.
                let (li, pre) = self.fused[i].unwrap_or((i, l.prefix));
                let o = origin + self.text_origin(li, display).to_vec2();
                let g = self.galley(li);
                // Decorations.
                match p.kind {
                    Kind::Pocket => {
                        let r = Rect::from_min_size(
                            Pos2::new(origin.x + self.text_left, o.y - 11.0 * display.zoom),
                            Vec2::new(page_w, g.size().y + 22.0 * display.zoom),
                        );
                        let line = display.pocket_line();
                        if line > 0.0 {
                            painter.rect_stroke(r, 0.0, Stroke::new(line, pal.border), egui::StrokeKind::Inside);
                        }
                    }
                    // Hat: `text-decoration: underline double`; Block: a single
                    // underline. Under each line of the text only, as the
                    // desktop draws them.
                    Kind::Hat | Kind::Block if self.fused[i].is_none() => {
                        let under = if p.kind == Kind::Hat && display.typo.hat_double { 2 } else { 1 };
                        crate::chrome::text_lines(&painter, o, &g, display.px(display.kind_pt(p.kind)), pal.text, crate::chrome::TextLines { under, ..Default::default() });
                    }
                    Kind::Raw if self.fused[i].is_none() && p.table.is_empty() => {
                        let r = Rect::from_min_size(
                            Pos2::new(origin.x + self.text_left - 6.0, o.y - 6.0 * display.zoom),
                            Vec2::new(page_w + 12.0, g.size().y + 12.0 * display.zoom),
                        );
                        painter.rect_filled(r, 4.0, pal.raw_bg);
                    }
                    _ => {}
                }
                let miss = if self.spell.is_some() && !self.read_mode { self.misspellings(i) } else { Vec::new() };
                let p = &self.doc.paras[i];
                // Commented text.
                if self.show_comments {
                    let mut at = 0usize;
                    for r in &p.runs {
                        let n = r.text.chars().count();
                        if !r.marks.comments.is_empty() {
                            let resolved = r.marks.comments.iter().all(|id| self.doc.threads.iter().any(|t| &t.id == id && t.resolved()));
                            let c = if resolved { pal.comment.gamma_multiply(0.4) } else { pal.comment };
                            for rr in range_rects(&g, at + pre, at + n + pre) {
                                let rr = rr.translate(o.to_vec2()).expand2(Vec2::new(0.0, 1.0));
                                painter.rect_filled(rr, 0.0, c);
                                // Comments dotted.
                                if display.annotation_shapes {
                                    shape_line(&painter, rr, 1, egui::Color32::from_rgb(0xB0, 0x80, 0x00));
                                }
                            }
                        }
                        at += n;
                    }
                }
                // Repair Paragraph Integrity matches, green (stronger when single).
                if let Some(r) = &self.repair {
                    let single = r.matches.len() == 1;
                    for &(k, a, b) in &r.matches {
                        if k == i {
                            let c = egui::Color32::from_rgba_unmultiplied(0x2E, 0xA0, 0x43, if single { 140 } else { 70 });
                            for rr in range_rects(&g, a + pre, b + pre) {
                                painter.rect_filled(rr.translate(o.to_vec2()), 2.0, c);
                            }
                        }
                    }
                }
                // Select Similar: the scope tinted, each match outlined.
                if let Some((sa, sb)) = self.shadow.scope.filter(|(sa, sb)| sa.para <= i && i <= sb.para) {
                    let a = if sa.para == i { sa.offset } else { 0 };
                    let b = if sb.para == i { sb.offset } else { p.len() };
                    for r in range_rects(&g, a + pre, b + pre) {
                        painter.rect_filled(r.translate(o.to_vec2()), 0.0, egui::Color32::from_rgba_unmultiplied(0xF0, 0x90, 0x20, 36));
                    }
                }
                // Find matches.
                if let Some((sa, sb)) = self.find.scope.filter(|(sa, sb)| sa.para <= i && i <= sb.para) {
                    let a = if sa.para == i { sa.offset } else { 0 };
                    let b = if sb.para == i { sb.offset } else { p.len() };
                    for r in range_rects(&g, a + pre, b + pre) {
                        painter.rect(r.translate(o.to_vec2()), 0.0, pal.find_scope.0, Stroke::new(1.0_f32, pal.find_scope.1), egui::StrokeKind::Inside);
                    }
                }
                self.paint_hits(&painter, &pal.find, &g, i, pre, o, false);
                // Background color's dot grid (`data-shading-cue="dots"`): 4 px
                // apart, in the fill mixed toward the text color over it.
                // Not where a highlight covers it.
                if display.distinguish_shading {
                    let unread = self.layouts[i].as_ref().filter(|_| display.marker_pill).map(|l| l.unread.clone()).unwrap_or_default();
                    paint_dots(&painter, &g, &p.runs, pre, o, display, &|a, b| unread.iter().any(|&(x, y)| x <= a && b <= y));
                }
                if li == i {
                    match (p.kind == Kind::Raw).then(|| self.tbl_layouts.get(&p.rev)).flatten() {
                        Some(tl) => {
                            let tl = tl.clone();
                            self.paint_table(ui, &painter, display, &tl, i, o);
                        }
                        None => painter.galley(o, g.clone(), pal.text),
                    }
                }
                let p = &self.doc.paras[i];
                self.paint_hits(&painter, &pal.find, &g, i, pre, o, true);
                // Emphasis is boxed (the desktop's default `emphasisBox`: a 1 pt
                // border hugging the text, #333 on the paper-white page).
                {
                    let hid = self.read_mode.then(|| cardmirror_core::readmode::hidden_runs(&self.doc.paras, i, &display.read));
                    let boxes = display.emphasis_spans(p, hid.as_deref());
                    let line = display.box_line();
                    let stroke = Stroke::new(line, crate::chrome::override_color("pmd-c-emphasis-box").unwrap_or(egui::Color32::from_rgb(0x33, 0x33, 0x33)));
                    for (a, b) in boxes {
                        for rr in ink_rects(&g, a + pre, b + pre) {
                            painter.rect_stroke(rr.translate(o.to_vec2()).expand(line), 0.0, stroke, egui::StrokeKind::Inside);
                        }
                    }
                }
                // Flashcard anchors: a soft blue wash over the text (`learn-highlight-plugin`;
                // drawn after it so highlight backgrounds don't hide it).
                for &(a, b) in self.learn_ranges.iter().filter(|(a, b)| a.para <= i && i <= b.para) {
                    let x = if a.para == i { a.offset } else { 0 };
                    let y = if b.para == i { b.offset } else { p.len() };
                    for r in range_rects(&g, x + pre, y + pre) {
                        let r = r.translate(o.to_vec2());
                        painter.rect_filled(r, 2.0, egui::Color32::from_rgba_unmultiplied(0x40, 0x90, 0xF0, 50));
                        // `annotationShapes`: flashcards solid.
                        if display.annotation_shapes {
                            shape_line(&painter, r, 0, egui::Color32::from_rgb(0x30, 0x70, 0xE0));
                        }
                    }
                }
                // Private notes' anchors: a green wash, doubled underline.
                for &(a, b) in self.note_ranges.iter().filter(|(a, b)| a.para <= i && i <= b.para) {
                    let x = if a.para == i { a.offset } else { 0 };
                    let y = if b.para == i { b.offset } else { p.len() };
                    for r in range_rects(&g, x + pre, y + pre) {
                        let r = r.translate(o.to_vec2());
                        let green = egui::Color32::from_rgb(0x2E, 0xA0, 0x43);
                        painter.rect_filled(r, 2.0, green.gamma_multiply(0.22));
                        // Private notes doubled.
                        if display.annotation_shapes {
                            shape_line(&painter, r, 3, green);
                        }
                    }
                }
                // AI questions' anchors: a purple wash, doubled underline.
                for &(a, b) in self.ai_thread_ranges.iter().filter(|(a, b)| a.para <= i && i <= b.para) {
                    let x = if a.para == i { a.offset } else { 0 };
                    let y = if b.para == i { b.offset } else { p.len() };
                    for r in range_rects(&g, x + pre, y + pre) {
                        let r = r.translate(o.to_vec2());
                        let purple = egui::Color32::from_rgb(0x8B, 0x5C, 0xF6);
                        painter.rect_filled(r, 2.0, purple.gamma_multiply(0.22));
                        // AI threads dashed.
                        if display.annotation_shapes {
                            shape_line(&painter, r, 2, purple);
                        }
                    }
                }
                // AI at work: a purple wash; a refused edit flashes amber.
                let flash_on = ui.input(|inp| inp.time) <= self.ai_flash_until;
                for (set, color) in [(&self.ai_ranges, egui::Color32::from_rgb(0x8A, 0x4F, 0xE0)), (if flash_on { &self.ai_flash } else { &self.ai_none }, egui::Color32::from_rgb(0xF0, 0xA0, 0x20))] {
                    for &(a, b) in set.iter().filter(|(a, b)| a.para <= i && i <= b.para) {
                        let x = if a.para == i { a.offset } else { 0 };
                        let y = if b.para == i { b.offset } else { p.len() };
                        for r in range_rects(&g, x + pre, y + pre) {
                            painter.rect_filled(r.translate(o.to_vec2()), 2.0, color.gamma_multiply(0.28));
                        }
                    }
                }
                for (a, b, label) in self.partner_leases.iter().filter(|(a, b, _)| a.para <= i && i <= b.para) {
                    let x = if a.para == i { a.offset } else { 0 };
                    let y = if b.para == i { b.offset } else { p.len() };
                    let purple = egui::Color32::from_rgb(0x8A, 0x4F, 0xE0);
                    for (k, r) in range_rects(&g, x + pre, y + pre).into_iter().enumerate() {
                        let r = r.translate(o.to_vec2());
                        painter.rect_filled(r, 2.0, purple.gamma_multiply(0.18));
                        if k == 0 && a.para == i {
                            painter.text(r.left_top() - egui::vec2(0.0, 2.0), egui::Align2::LEFT_BOTTOM, label, egui::FontId::proportional(10.0), purple);
                        }
                    }
                }
                // Select Similar matches, outlined over the text (highlight
                // backgrounds paint with it).
                let pieces: Vec<(Pos, Pos)> = if self.shadow.selection_look { self.shadow.matches.iter().copied().chain(self.shadow.pending).collect() } else { self.shadow.pending.into_iter().collect() };
                for &(a, b) in pieces.iter().filter(|(a, b)| a.para <= i && i <= b.para) {
                    let x = if a.para == i { a.offset } else { 0 };
                    let y = if b.para == i { b.offset } else { p.len() };
                    for r in range_rects(&g, x + pre, y + pre) {
                        painter.rect_filled(r.translate(o.to_vec2()), 0.0, pal.selection);
                    }
                }
                for &(a, b) in self.shadow.matches.iter().filter(|(a, _)| a.para == i && !self.shadow.selection_look) {
                    for r in range_rects(&g, a.offset + pre, b.offset + pre) {
                        let r = r.translate(o.to_vec2());
                                                let c = egui::Stroke::new(1.0_f32, egui::Color32::from_rgb(0xD0, 0x70, 0x00));
                        let (tl, tr, br, bl) = (r.left_top(), r.right_top(), r.right_bottom(), r.left_bottom());
                        painter.extend(egui::Shape::dashed_line(&[tl, tr, br, bl, tl], c, 3.0, 2.0));
                    }
                }
                // Misspellings: a red wavy underline (none in read mode).
                {
                    for &(a, b) in &miss {
                        for rr in range_rects(&g, a + pre, b + pre) {
                            let rr = rr.translate(o.to_vec2());
                            let (y, step) = (rr.bottom() - 1.0, 2.5 * display.zoom.max(0.8));
                            let mut pts = Vec::new();
                            let mut x = rr.left();
                            let mut up = true;
                            while x <= rr.right() {
                                pts.push(Pos2::new(x, if up { y - step / 2.0 } else { y + step / 2.0 }));
                                x += step;
                                up = !up;
                            }
                            if pts.len() > 1 {
                                painter.add(egui::Shape::line(pts, Stroke::new(1.0_f32, egui::Color32::from_rgb(0xE0, 0x30, 0x30))));
                            }
                        }
                    }
                }
                // Pictures, in the boxes the layout reserved for them (read
                // mode hides them, as the desktop's does).
                let mut ci = 0usize;
                let imgs: Vec<(usize, Arc<cardmirror_core::Image>)> = p
                    .runs
                    .iter()
                    .filter_map(|r| {
                        let at = ci;
                        ci += r.text.chars().count();
                        r.image.clone().filter(|_| !self.read_mode).map(|im| (at, im))
                    })
                    .collect();
                // Reading marks, as flag pills in the room the layout left.
                if display.marker_pill {
                    let mut at = 0usize;
                    for r in &p.runs {
                        let n = r.text.chars().count();
                        if cardmirror_core::edit::is_marker_run(r) {
                            let c = picture_end(&g, at + pre).translate(o.to_vec2());
                            // The first hidden letter comes after the room left for the pill.
                            let row = g.rows.get(g.layout_from_cursor(CCursor::new(at + pre)).row);
                            let base = row.and_then(|r| r.glyphs.iter().max_by(|a, b| a.font_ascent.total_cmp(&b.font_ascent)).map(|g| g.pos.y)).map_or(c.max.y, |b| o.y + row.map_or(0.0, |r| r.pos.y) + b);
                            let w = display.pill_width(&r.text);
                            paint_pill(ui, &painter, Pos2::new(c.min.x - w, base), w, &r.text, display, self.id.with(("pill", i, at)));
                        }
                        at += n;
                    }
                }
                // Footnote numbers (endnotes in roman numerals, like Word).
                let mut before = self.notes_before[i];
                let mut ci = 0usize;
                for r in &p.runs {
                    let at = ci;
                    ci += r.text.chars().count();
                    let Some(n) = &r.note else { continue };
                    let label = crate::display::next_note(&mut before, n.endnote);
                    let glyph = picture_end(&g, at + pre).translate(o.to_vec2());
                    let (font, w) = display.note_look(p.kind, &r.marks, &label);
                    let rect = Rect::from_min_max(Pos2::new(glyph.min.x - w, glyph.min.y), Pos2::new(glyph.min.x, glyph.max.y.max(glyph.min.y + font.size * 1.2)));
                    painter.text(
                        Pos2::new(rect.min.x + 1.0, rect.min.y - font.size * 0.12),
                        egui::Align2::LEFT_TOP,
                        label,
                        font,
                        pal.link,
                    );
                    let hover = ui.interact(rect, self.id.with(("note", i, at)), Sense::click());
                    if hover.clicked() {
                        self.open_note = Some(OpenNote { pos: Pos::new(i, at), endnote: n.endnote, text: n.plain_text(), editing: false, at: None, fresh: true });
                    }
                    if let Some(open) = self.open_note.as_mut().filter(|o| o.pos == Pos::new(i, at)) {
                        open.at = Some(rect);
                    }
                    hover.on_hover_text(if n.content.is_empty() { "(empty note)".to_string() } else { n.plain_text() });
                }
                for (at, im) in imgs {
                    let (w, h) = display.image_size(&im, self.wrap - (indent_px(&self.doc.paras[i], display) + self.num_indent.get(i).copied().unwrap_or(0.0)));
                    let glyph = picture_end(&g, at + pre).translate(o.to_vec2());
                    let r = Rect::from_min_max(Pos2::new(glyph.min.x - w, glyph.max.y - h), Pos2::new(glyph.min.x, glyph.max.y));
                    match self.texture(ui.ctx(), &im) {
                        Some(tex) => {
                            painter.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), egui::Color32::WHITE);
                        }
                        None => {
                            painter.rect_filled(r, 2.0, pal.raw_bg);
                            painter.text(r.center(), egui::Align2::CENTER_CENTER, format!("[{}]", im.content_type), egui::FontId::proportional(12.0), pal.muted);
                        }
                    }
                    self.pics.push((Pos::new(i, at), r));
                    let selected = picked.is_none() && !self.sel.is_empty() && Pos::new(i, at) >= sf && Pos::new(i, at + 1) <= st;
                    if selected {
                        painter.rect_filled(r, 0.0, pal.selection);
                    }
                }
                let p = &self.doc.paras[i];
                // Selection.
                if picked.is_none() && !self.picking && !self.sel.is_empty() && i >= sf.para && i <= st.para {
                    let a = if i == sf.para { sf.offset } else { 0 };
                    let b = if i == st.para { st.offset } else { p.len() };
                    let mut rects = range_rects(&g, a + pre, b + pre);
                    if self.fused[i].is_some() {
                        // Flowed paragraphs have no break of their own to show.
                    } else if p.kind == Kind::Raw || (rects.is_empty() && i != st.para) {
                        rects = vec![Rect::from_min_size(Pos2::ZERO, Vec2::new(g.size().x.max(6.0), g.size().y))];
                    } else if i != st.para {
                        // Show the paragraph break as selected.
                        if let Some(last) = g.rows.last() {
                            rects.push(Rect::from_min_size(
                                Pos2::new(last.pos.x + last.size.x, last.pos.y),
                                Vec2::new(6.0 * display.zoom, last.size.y),
                            ));
                        }
                    }
                    for r in rects {
                        painter.rect_filled(r.translate(o.to_vec2()), 0.0, pal.selection);
                    }
                }
                i += 1;
            }
            // Partners' selections and carets (collab-cursors.ts).
            for rc in &self.remote_cursors {
                let (a, h) = (self.doc.clamp(rc.anchor), self.doc.clamp(rc.head));
                let (sf, st) = if a <= h { (a, h) } else { (h, a) };
                let visible = |k: usize| self.layouts.get(k).is_some_and(|l| l.is_some()) && self.tops[k] <= vis_bot && self.tops[k] + self.layouts[k].as_ref().unwrap().height >= vis_top;
                if sf != st {
                    let tint = rc.color.gamma_multiply(0.22);
                    for k in sf.para..=st.para {
                        if !visible(k) || self.doc.paras[k].kind == Kind::Raw {
                            continue;
                        }
                        let (lk, pk) = self.fused[k].unwrap_or((k, self.prefix(k)));
                        let lg = self.galley(lk);
                        let o = origin + self.text_origin(k, display).to_vec2();
                        let x0 = if k == sf.para { sf.offset } else { 0 };
                        let x1 = if k == st.para { st.offset } else { self.doc.paras[k].len() };
                        for r in range_rects(&lg, x0 + pk, x1 + pk) {
                            painter.rect_filled(r.translate(o.to_vec2()), 0.0, tint);
                        }
                    }
                }
                if visible(h.para) {
                    let r = self.cursor_rect(h, display).translate(origin.to_vec2());
                    painter.line_segment([r.left_top(), r.left_bottom()], Stroke::new(2.0_f32, rc.color));
                    let font = egui::FontId::proportional(11.0 * display.zoom.max(0.8));
                    let galley = painter.layout_no_wrap(rc.name.clone(), font, egui::Color32::WHITE);
                    let size = galley.size() + Vec2::new(6.0, 2.0);
                    // Above the caret, or below it where the top of the view would cut it off.
                    let y = if r.top() - size.y < painter.clip_rect().top() { r.bottom() } else { r.top() - size.y };
                    let tag = Rect::from_min_size(Pos2::new(r.left() - 1.0, y), size);
                    painter.rect_filled(tag, 2.0, rc.color);
                    painter.galley(tag.min + Vec2::new(3.0, 1.0), galley, egui::Color32::WHITE);
                }
            }
            self.marker_bars(ui, origin, display);
            self.type_in_cell(ui, display, origin, has_focus && !resp.clicked() && self.cell_drag.is_none(), clipboard);
            self.column_borders(ui, origin, display);
            self.paint_pickup(ui, origin, display);
            self.picture_tools(ui, display);
            // Cursor.
            if has_focus && !self.read_mode && !self.picking && self.cells_selected().is_none() {
                let blink = self.opts.steady_caret || (ui.input(|i| i.time) * 2.0) as i64 % 2 == 0 || ui.input(|i| i.pointer.any_down());
                let r = self.cursor_rect(self.sel.head, display).translate(origin.to_vec2());
                if blink && picked.is_none() {
                    painter.line_segment([r.left_top(), r.left_bottom()], Stroke::new(1.5_f32, pal.cursor));
                }
                ui.ctx().request_repaint_after(Duration::from_millis(500));
                // IME candidate window placement.
                ui.ctx().output_mut(|o| {
                    o.ime = Some(egui::output::IMEOutput { rect, cursor_rect: r });
                });
            }

            if self.scroll_to_cursor {
                self.scroll_to_cursor = false;
                let r = self.cursor_rect(self.sel.head, display).translate(origin.to_vec2()).expand(24.0);
                ui.scroll_to_rect(r, None);
            }

            if std::mem::take(&mut self.find.reveal) {
                let cell = self.cell_edit.as_ref().and_then(|e| {
                    let tl = self.tbl_layouts.get(&self.doc.paras[e.para].rev)?;
                    let c = tl.cells.iter().find(|c| (c.r, c.c) == (e.r, e.c))?;
                    let at = c.rect.min + cell_pad(display) + Vec2::new(0.0, self.tops[e.para]);
                    Some(caret_rect(&c.galley, CCursor::new(e.sel.1)).translate(at.to_vec2()))
                });
                let r = cell.unwrap_or_else(|| self.cursor_rect(self.sel.head, display));
                ui.scroll_to_rect(r.translate(origin.to_vec2()), Some(egui::Align::Center));
            }

            // Keep the text a screen either side of the view, so scrolling
            // has it ready, and let the rest go.
            let h = viewport.height();
            let (a, b) = (self.para_at_y(vis_top - h), self.para_at_y(vis_bot + h));
            self.trim_galleys(a, b);
        });
    }

    /// The footnote or endnote at `pos`.
    pub fn note_at(&self, pos: Pos) -> Option<Arc<cardmirror_core::Note>> {
        let mut at = 0;
        for r in &self.doc.paras.get(pos.para)?.runs {
            if at == pos.offset && r.note.is_some() {
                return r.note.clone();
            }
            at += r.text.chars().count();
        }
        None
    }

    pub fn delete_note(&mut self, pos: Pos) {
        if !self.locked() && self.note_at(pos).is_some() {
            self.checkpoint(EditKind::Other);
            let at = self.doc.delete(pos, Pos::new(pos.para, pos.offset + 1));
            self.sel = Selection::caret(at);
        }
    }

    /// Replace the note at `pos` with plain text (the TS popover's editor).
    pub fn set_note_text(&mut self, pos: Pos, text: &str) {
        let mut at = 0;
        let mut idx = None;
        for (k, r) in self.doc.paras[pos.para].runs.iter().enumerate() {
            if at == pos.offset && r.note.is_some() {
                idx = Some(k);
                break;
            }
            at += r.text.chars().count();
        }
        let Some(k) = idx else { return };
        self.checkpoint(EditKind::Other);
        let endnote = self.doc.paras[pos.para].runs[k].note.as_ref().is_some_and(|n| n.endnote);
        self.doc.paras[pos.para].runs[k].note = Some(Arc::new(cardmirror_core::Note::from_plain(endnote, text)));
        self.doc.paras[pos.para].touch();
    }

    /// Insert an empty footnote (or endnote) at the cursor and open it for editing.
    pub fn insert_note(&mut self, endnote: bool) {
        if self.locked() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let at = if self.sel.is_empty() { self.sel.head } else { self.delete_selection() };
        let para = Para::new(Kind::Normal, vec![cardmirror_core::Run::note(cardmirror_core::Note { endnote, content: vec![] }, Marks::default())]);
        let end = self.doc.insert_slice(at, &[para]);
        self.sel = Selection::caret(end);
        self.open_note = Some(OpenNote { pos: at, endnote, text: String::new(), editing: true, at: None, fresh: true });
        self.moved();
    }

    /// Insert paragraphs at the cursor (quick cards), replacing a selection.
    pub fn insert_paras(&mut self, paras: &[Para]) {
        if self.locked() || paras.is_empty() {
            return;
        }
        self.insert_paras_unlocked(paras);
    }

    /// A block macro (`replaceSelection` of a closed slice): split at the
    /// caret and put the paragraphs in whole, styles kept.
    pub fn insert_blocks_at_cursor(&mut self, paras: &[Para]) {
        if self.locked() || paras.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let at = if self.sel.is_empty() { self.sel.head } else { self.delete_selection() };
        let end = self.doc.insert_blocks(at, paras);
        self.sel = Selection::caret(end);
        self.moved();
    }

    /// Nothing outside may change this document (the user has it locked).
    pub fn closed_to_apps(&self) -> bool {
        self.read_mode || self.reader_view || self.read_only
    }

    /// An outside app's insert at the caret, as one Undo step. Returns the
    /// headings it made.
    pub fn external_insert(&mut self, i: &crate::bridge::Insert) -> Vec<usize> {
        use cardmirror_core::external;
        self.checkpoint(EditKind::Other);
        let after = self.opts.insert_after_section;
        let rich = i.html.as_deref().and_then(|h| external::insert_html(&mut self.doc, self.sel, h, i.new_paragraph, after));
        let r = rich.unwrap_or_else(|| external::insert(&mut self.doc, self.sel, &i.text, &i.role, i.new_paragraph, &i.cite_tokens, after));
        self.sel = r.sel;
        self.typing_marks = None;
        self.moved();
        r.headings
    }

    /// An outside app rewrites paragraph `i`. Nothing scrolls and the caret
    /// stays with its text: flow apps send this as someone types.
    pub fn external_replace(&mut self, i: usize, text: &str) {
        self.checkpoint(EditKind::Other);
        let (at, gone, added) = cardmirror_core::external::replace_line(&mut self.doc, i, text);
        let shift = |p: Pos| match p.offset {
            o if p.para != i || o <= at => p,
            o if o >= at + gone => Pos::new(i, o - gone + added),
            _ => Pos::new(i, at + added),
        };
        self.sel = Selection { anchor: shift(self.sel.anchor), head: shift(self.sel.head) };
        self.goal_x = None;
    }

    /// An outside app adds a line after the one at `i` (after its card, for a
    /// tag). Returns the new paragraph.
    pub fn external_insert_after(&mut self, i: usize, text: &str) -> usize {
        self.checkpoint(EditKind::Other);
        let n = cardmirror_core::external::insert_after(&mut self.doc, i, text);
        for p in [&mut self.sel.anchor, &mut self.sel.head] {
            p.para += usize::from(p.para >= n);
        }
        self.goal_x = None;
        n
    }

    /// Received cards in read mode go to the end of the document
    /// (`insertReceivedItem` lets them through read mode's lock); the
    /// Reading view and read-only documents still refuse.
    pub fn append_received(&mut self, paras: &[Para]) {
        if self.reader_view || self.read_only || paras.is_empty() {
            return;
        }
        let last = self.doc.paras.len() - 1;
        self.sel = Selection::caret(Pos::new(last, self.doc.paras[last].len()));
        self.insert_paras_unlocked(paras);
    }

    fn insert_paras_unlocked(&mut self, paras: &[Para]) {
        self.checkpoint(EditKind::Other);
        let at = if self.sel.is_empty() { self.sel.head } else { self.delete_selection() };
        // A single body paragraph goes in inline, like pasting a phrase;
        // anything with structure snaps to the nearest place it fits, so a
        // card never splits the card the caret is in (`insertAtCursorPos`).
        // A blank document's one empty line is replaced rather than left
        // above the insert.
        let blank = self.doc.paras.len() == 1 && self.doc.paras[0].kind == Kind::Normal && self.doc.paras[0].is_empty();
        let end = match self.doc.insert_slot(at, paras, self.opts.insert_after_section) {
            None => self.doc.insert_slice(at, paras),
            Some(_) if blank => self.doc.insert_blocks(at, paras),
            Some(i) => self.doc.insert_blocks_before(i, paras),
        };
        self.sel = Selection::caret(end);
        self.moved();
    }

    /// What "Add Quick Card" captures: the selection, else the card or
    /// section at the cursor.
    pub fn capture(&mut self) -> Vec<Para> {
        self.take_unit()
    }

    /// Text of the nearest pocket, hat or block at or above the cursor (the
    /// default quick card name).
    pub fn heading_text(&self) -> String {
        let above = &self.doc.paras[..=self.sel.from().para];
        above.iter().rfind(|p| matches!(p.kind, Kind::Pocket | Kind::Hat | Kind::Block)).map(|p| p.text().trim().to_string()).unwrap_or_default()
    }

    /// Apply a finished card cut as one undoable edit. False if the card
    /// changed while the model was working.
    pub fn apply_cut(&mut self, f: &crate::cutter::Focused, spans: &[crate::cutter::MarkSpan], layers: Option<&[&str]>, color: &str) -> bool {
        let unchanged = f.body.iter().enumerate().all(|(k, &i)| self.doc.paras.get(i).map(|p| p.text()) == Some(f.card.paras[k].clone()));
        if !unchanged {
            return false;
        }
        self.checkpoint(EditKind::Other);
        crate::cutter::apply_spans(&mut self.doc, f, spans, layers, color)
    }

    /// Insert whole paragraphs before paragraph `before` (a section dragged
    /// in from another pane's outline: cross-pane drag copies).
    pub fn insert_blocks_before(&mut self, before: usize, paras: &[Para]) {
        if self.locked() || paras.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let mut items = paras.to_vec();
        items.iter_mut().for_each(|p| p.zone = None);
        let at = Pos::new(before.min(self.doc.paras.len() - 1), 0);
        let end = if before >= self.doc.paras.len() {
            self.doc.insert_blocks(self.doc.end(), &items)
        } else {
            self.doc.insert_blocks(at, &items)
        };
        self.sel = Selection::caret(end);
        self.moved();
    }

    /// Take the merged document from a co-editing session. The cursor keeps
    /// its paragraph and offset (clamped); local undo history is cleared,
    /// since it no longer describes this document.
    pub fn apply_remote(&mut self, remote: Doc) {
        let mut d = remote;
        d.threads = std::mem::take(&mut self.doc.threads);
        d.doc_id = self.doc.doc_id.take();
        d.raw_namespaces = std::mem::take(&mut self.doc.raw_namespaces);
        for p in &mut d.paras {
            p.touch();
        }
        self.doc = d;
        self.remote_gen += 1;
        self.sel.anchor = self.doc.clamp(self.sel.anchor);
        self.sel.head = self.doc.clamp(self.sel.head);
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
        self.dirty = true;
    }

    /// An AI call's write: one undo step, every paragraph's layout redone.
    pub fn ai_write<R>(&mut self, f: impl FnOnce(&mut Doc) -> R) -> R {
        self.checkpoint(EditKind::Other);
        let r = f(&mut self.doc);
        self.doc.ensure_nonempty();
        for p in &mut self.doc.paras {
            p.touch();
        }
        self.sel.anchor = self.doc.clamp(self.sel.anchor);
        self.sel.head = self.doc.clamp(self.sel.head);
        r
    }

    /// Put the text back as it was (an edit inside text an AI call holds is
    /// refused).
    pub fn refuse_edit(&mut self, paras: Vec<Para>) {
        self.doc.paras = paras;
        for p in &mut self.doc.paras {
            p.touch();
        }
        self.sel.anchor = self.doc.clamp(self.sel.anchor);
        self.sel.head = self.doc.clamp(self.sel.head);
        self.changes += 1;
    }

    /// Take the other view's document (a second window on the same document):
    /// the cursor keeps its paragraph and offset (clamped), the dirty flag is
    /// the other view's, and the undo history goes, since it describes a
    /// document that has since changed in the other window.
    pub fn follow(&mut self, d: Doc, dirty: bool) {
        self.doc = d;
        self.remote_gen += 1;
        for p in &mut self.doc.paras {
            p.touch();
        }
        self.doc.ensure_nonempty();
        self.sel.anchor = self.doc.clamp(self.sel.anchor);
        self.sel.head = self.doc.clamp(self.sel.head);
        self.undo.clear();
        self.redo.clear();
        self.last_edit = None;
        self.dirty = dirty;
        self.changes += 1;
    }

    /// Take the file's version from disk (Reload From Disk, or a clean
    /// document following a change saved elsewhere). The cursor keeps its
    /// paragraph and offset (clamped), the scroll stays, and the undo history
    /// stays (its snapshots are whole documents).
    pub fn reload_from_disk(&mut self, mut d: Doc) {
        for p in &mut d.paras {
            p.touch();
        }
        self.doc = d;
        self.doc.ensure_nonempty();
        self.sel.anchor = self.doc.clamp(self.sel.anchor);
        self.sel.head = self.doc.clamp(self.sel.head);
        self.last_edit = None;
        self.dirty = false;
    }

    // ---------- linked copies ----------

    pub fn insert_zone(&mut self, source: &Doc, heading: &str, source_ref: &str, source_ref_base: &str, source_abs: &str, source_name: &str, live: bool) -> Result<(), String> {
        if self.locked() {
            return Err("editing is locked".into());
        }
        self.checkpoint(EditKind::Other);
        let at = if self.sel.is_empty() { self.sel.head } else { self.delete_selection() };
        let now = now_ms();
        match self.doc.insert_zone(at, source, heading, source_ref, source_ref_base, source_abs, source_name, live, now) {
            Ok(end) => {
                self.sel = Selection::caret(end);
                self.moved();
                Ok(())
            }
            Err(e) => {
                self.undo();
                Err(e.to_string())
            }
        }
    }

    pub fn refresh_zone(&mut self, id: u32, source: &Doc, source_name: Option<&str>) -> Result<(), String> {
        self.checkpoint(EditKind::Other);
        let r = self.doc.refresh_zone(id, source, source_name, now_ms()).map_err(|e| e.to_string());
        self.sel = Selection::caret(self.doc.clamp(self.sel.head));
        if r.is_ok() {
            self.zone_status.insert(id, ZoneStatus::default());
        }
        r
    }

    /// Delete a linked copy and everything in it.
    pub fn delete_zone(&mut self, id: u32) {
        let idx: Vec<usize> = (0..self.doc.paras.len()).filter(|&k| self.doc.paras[k].zone == Some(id)).collect();
        let (Some(&a), Some(&b)) = (idx.first(), idx.last()) else { return };
        self.checkpoint(EditKind::Other);
        self.doc.paras.drain(a..=b);
        if self.doc.paras.is_empty() {
            self.doc.paras.push(Para::text_para(Kind::Normal, ""));
        }
        self.zone_status.remove(&id);
        self.sel = Selection::caret(Pos::new(a.min(self.doc.paras.len() - 1), 0));
        self.moved();
    }

    /// Highlight and background colors, most used first.
    fn color_rank(&self) -> (Vec<String>, Vec<String>) {
        let (mut hl, mut sh): (std::collections::HashMap<String, usize>, std::collections::HashMap<String, usize>) = Default::default();
        for p in &self.doc.paras {
            for r in &p.runs {
                let n = r.text.chars().count();
                if let Some(h) = &r.marks.highlight {
                    *hl.entry(h.to_lowercase()).or_default() += n;
                }
                if let Some(c) = &r.marks.shading {
                    *sh.entry(c.to_lowercase()).or_default() += n;
                }
            }
        }
        let order = |m: std::collections::HashMap<String, usize>| {
            let mut v: Vec<(String, usize)> = m.into_iter().collect();
            v.sort_by(|a, b| b.1.cmp(&a.1).then(a.0.cmp(&b.0)));
            v.into_iter().map(|x| x.0).collect()
        };
        (order(hl), order(sh))
    }

    /// Paragraph `i`'s box in content coordinates, without the gap above it.
    fn para_box(&self, i: usize, display: &Display) -> (f32, f32) {
        let l = self.layouts[i].as_ref().unwrap();
        let top = self.tops[i] + (l.above - display.space_above(self.doc.paras[i].kind)).max(0.0);
        (top, self.tops[i] + l.height)
    }

    /// The desktop's card rail and linked-copy chrome: a 2 px grey line
    /// left of the card under the pointer (`.pmd-card:hover`), and for a
    /// linked copy a teal rail with a link glyph at its head (shown while
    /// the pointer is over it) whose menu has the source and the actions.
    fn paint_rails(&mut self, ui: &mut egui::Ui, painter: &egui::Painter, origin: Pos2, display: &Display, first: usize, vis_bot: f32) {
        let n = self.doc.paras.len();
        if n == 0 || self.reader_view {
            return;
        }
        let hover = ui.input(|i| i.pointer.hover_pos()).filter(|p| ui.clip_rect().contains(*p)).map(|p| p - origin.to_vec2());
        // A card's own left edge, under where loose text starts.
        let rail_x = origin.x + self.text_left;
        let teal = egui::Color32::from_rgb(0x2F, 0x8A, 0x8A);
        let mut on_zone = None;
        // Linked copies with a paragraph on screen.
        let mut k = first;
        while k < n && self.tops[k] <= vis_bot {
            let Some(zid) = self.doc.paras[k].zone else {
                k += 1;
                continue;
            };
            let mut a = k;
            while a > 0 && self.doc.paras[a - 1].zone == Some(zid) {
                a -= 1;
            }
            let mut b = k;
            while b + 1 < n && self.doc.paras[b + 1].zone == Some(zid) {
                b += 1;
            }
            let (top, _) = self.para_box(a, display);
            let (_, bot) = self.para_box(b, display);
            let over = hover.is_some_and(|p| p.y >= top && p.y < bot && p.x >= self.text_left - 18.0);
            let open = self.zone_menu.is_some_and(|m| m.0 == zid);
            let z = self.doc.zone(zid).cloned().unwrap_or_default();
            let st = self.zone_status.get(&zid).copied().unwrap_or_default();
            let edited = self.doc.zone_edited(zid);
            let (y0, y1) = (origin.y + top, origin.y + bot);
            if z.live_view {
                // A live view: a dotted rail, always there, faint at rest.
                let c = teal.gamma_multiply(if over || open { 1.0 } else { 0.4 });
                let mut y = y0 + 15.0;
                while y < y1 {
                    painter.rect_filled(Rect::from_min_max(Pos2::new(rail_x, y), Pos2::new(rail_x + 2.0, (y + 4.0).min(y1))), 0.0, c);
                    y += 7.0;
                }
            } else if over || open {
                painter.rect_filled(Rect::from_min_max(Pos2::new(rail_x, y0 + 15.0), Pos2::new(rail_x + 2.0, y1)), 0.0, teal);
            }
            if (over || open || st.diverged) && !self.read_mode {
                let gr = Rect::from_min_size(Pos2::new(rail_x - 7.0, y0), Vec2::splat(15.0));
                let r = ui.interact(gr, self.id.with(("zone-glyph", zid)), Sense::click());
                let warn = edited || st.missing;
                let fg = if warn { egui::Color32::from_rgb(0xB2, 0x6A, 0x00) } else { teal };
                painter.rect_filled(gr, 3.0, if r.hovered() { egui::Color32::from_rgb(0xE5, 0xF2, 0xF2) } else { egui::Color32::WHITE });
                crate::chrome::paint_icon(ui, gr.center(), 12.0, if edited { "link-broken" } else { "link" }, fg);
                if st.diverged {
                    let c = gr.right_top() + Vec2::new(-1.0, 1.0);
                    painter.circle(c, 3.0, egui::Color32::from_rgb(0xC0, 0x50, 0x4D), Stroke::new(1.0_f32, egui::Color32::WHITE));
                }
                let state = match (st.diverged, edited) {
                    (true, true) => " (edited \u{b7} source updated)",
                    (true, false) => " (source updated)",
                    (false, true) => " (edited)",
                    _ => "",
                };
                let tip = if st.diverged { format!("Linked copy{state} \u{2014} source has new content; Refresh to update") } else { format!("Linked copy{state} \u{2014} source & actions") };
                if r.on_hover_text(tip).clicked() {
                    self.zone_menu = if open { None } else { Some((zid, Pos2::new(rail_x - 7.0 - origin.x, top + 17.0))) };
                }
            }
            if over {
                on_zone = Some(zid);
            }
            k = b + 1;
        }
        // The card under the pointer, outside a linked copy.
        if let (Some(p), None) = (hover, on_zone) {
            let i = self.para_at_y(p.y).min(n - 1);
            if self.doc.paras[i].zone.is_none() && p.x >= self.text_left - 18.0 {
                let mut s0 = i;
                while s0 > 0 && matches!(self.doc.paras[s0].kind, Kind::Normal | Kind::Undertag | Kind::Raw) {
                    s0 -= 1;
                }
                if matches!(self.doc.paras[s0].kind, Kind::Tag | Kind::Analytic) {
                    let r = self.doc.card_range(s0);
                    let (top, _) = self.para_box(r.start, display);
                    let (_, bot) = self.para_box(r.end - 1, display);
                    if p.y >= top && p.y < bot {
                        let c = crate::chrome::override_color("pmd-c-card-hover").unwrap_or(egui::Color32::from_gray(if display.doc_dark() { 0x55 } else { 0xC0 }));
                        painter.rect_filled(Rect::from_min_max(Pos2::new(rail_x, origin.y + top), Pos2::new(rail_x + 2.0, origin.y + bot)), 0.0, c);
                    }
                }
            }
        }
        self.zone_menu_ui(ui, origin);
    }

    /// The linked copy's menu (`.pmd-transclusion-menu`).
    fn zone_menu_ui(&mut self, ui: &mut egui::Ui, origin: Pos2) {
        let Some((zid, at)) = self.zone_menu else { return };
        let Some(z) = self.doc.zone(zid).cloned() else {
            self.zone_menu = None;
            return;
        };
        let st = self.zone_status.get(&zid).copied().unwrap_or_default();
        let edited = self.doc.zone_edited(zid);
        let tk = crate::chrome::tokens_ui(ui);
        let teal = egui::Color32::from_rgb(0x2F, 0x8A, 0x8A);
        let sep = " \u{203a} ";
        let file = if z.in_doc() { "This document".to_string() } else { z.source_ref.rsplit('/').next().filter(|s| !s.is_empty()).map(str::to_string).unwrap_or_else(|| z.source_label.split(sep).next().unwrap_or("source").to_string()) };
        let section = if z.in_doc() { z.source_label.clone() } else { z.source_label.split(sep).skip(1).collect::<Vec<_>>().join(sep) };
        let status = if st.missing {
            "Source not found \u{b7} showing cached".to_string()
        } else if st.diverged {
            "Source has new content \u{b7} Refresh to update".to_string()
        } else if z.last_refreshed > 0.0 {
            let d = chrono::DateTime::from_timestamp_millis(z.last_refreshed as i64).map(|d| d.with_timezone(&chrono::Local).format("%b %-d").to_string()).unwrap_or_else(|| "earlier".into());
            format!("Synced {d}")
        } else {
            "Not yet refreshed".to_string()
        };
        let mut act = None;
        let area = egui::Area::new(self.id.with(("zone-menu", zid))).order(egui::Order::Foreground).fixed_pos(origin + at.to_vec2()).show(ui.ctx(), |ui| {
            egui::Frame::new().fill(tk.bg).stroke(Stroke::new(1.0_f32, tk.border_soft)).corner_radius(6).inner_margin(4).shadow(egui::epaint::Shadow { offset: [0, 2], blur: 12, spread: 0, color: egui::Color32::from_black_alpha(51) }).show(ui, |ui| {
                ui.set_min_width(200.0);
                ui.set_max_width(312.0);
                ui.spacing_mut().item_spacing.y = 1.0;
                egui::Frame::new().inner_margin(egui::Margin { left: 9, right: 9, top: 5, bottom: 6 }).show(ui, |ui| {
                    ui.spacing_mut().item_spacing.y = 2.0;
                    ui.horizontal(|ui| {
                        ui.spacing_mut().item_spacing.x = 6.4;
                        let (r, _) = ui.allocate_exact_size(Vec2::splat(13.0), Sense::hover());
                        crate::chrome::paint_icon(ui, r.center(), 13.0, "link", teal);
                        ui.add(egui::Label::new(egui::RichText::new(&file).size(12.5).strong().color(tk.text)).truncate());
                    });
                    let ind = 6.4 + 13.0;
                    if !section.is_empty() {
                        ui.horizontal(|ui| {
                            ui.add_space(ind);
                            ui.add(egui::Label::new(egui::RichText::new(&section).size(12.0).color(tk.text)).truncate());
                        });
                    }
                    ui.horizontal(|ui| {
                        ui.add_space(ind);
                        ui.label(egui::RichText::new(&status).size(11.0).color(tk.text_muted));
                        if edited {
                            ui.label(egui::RichText::new("Edited").size(11.0).strong().color(egui::Color32::from_rgb(0xB2, 0x6A, 0x00))).on_hover_text("This zone differs from the source. Refresh to reset.");
                        }
                    });
                });
                let (r, _) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 7.0), Sense::hover());
                ui.painter().hline(r.x_range(), r.center().y, Stroke::new(1.0_f32, tk.border_soft));
                let mut item = |ui: &mut egui::Ui, icon: &str, label: &str, a: ZoneAction| {
                    let (r, resp) = ui.allocate_exact_size(Vec2::new(ui.available_width(), 27.0), Sense::click());
                    if resp.hovered() {
                        ui.painter().rect_filled(r, 4.0, tk.bg_soft);
                    }
                    crate::chrome::paint_icon(ui, Pos2::new(r.left() + 9.0 + 7.0, r.center().y), 14.0, icon, tk.text);
                    ui.painter().text(Pos2::new(r.left() + 9.0 + 14.0 + 7.2, r.center().y), egui::Align2::LEFT_CENTER, label, egui::FontId::proportional(12.0), tk.text);
                    if resp.clicked() {
                        act = Some(a);
                    }
                };
                if z.in_doc() {
                    item(ui, "bookmark", "Go to source section", ZoneAction::OpenSource(zid));
                } else {
                    item(ui, "open", "Open source file", ZoneAction::OpenSource(zid));
                }
                item(ui, "reset", "Refresh from source", ZoneAction::Refresh(zid));
                item(ui, "search", "Check for updates", ZoneAction::CheckUpdates(zid));
                if !z.in_doc() {
                    item(ui, "search", "Re-pick source\u{2026}", ZoneAction::RePick(zid));
                }
                item(ui, "edit", "Unlink", ZoneAction::Detach(zid));
                item(ui, "trash", "Delete", ZoneAction::Delete(zid));
            });
        });
        let outside = ui.input(|i| i.pointer.any_pressed()) && !area.response.contains_pointer();
        let esc = ui.input(|i| i.key_pressed(egui::Key::Escape));
        if act.is_some() || esc || (outside && !area.response.contains_pointer()) {
            self.zone_menu = None;
        }
        if act.is_some() {
            self.zone_action = act;
        }
    }

    pub fn detach_zone(&mut self, id: u32) {
        self.checkpoint(EditKind::Other);
        self.doc.detach_zone(id);
        self.zone_status.remove(&id);
    }

    /// Shrink (cycle), Smart Shrink or Regrow on the card / selection.
    /// Returns a message when nothing could be done.
    pub fn shrink(&mut self, mode: ShrinkMode, normal_pt: f32, protect: bool) -> Option<&'static str> {
        if self.locked() {
            return None;
        }
        let pats = protect.then(|| cardmirror_core::shrink::compile_protections(&self.shrink_rules));
        let (a, b) = (self.sel.from(), self.sel.to());
        let mut probe = self.doc.clone();
        let ok = match mode {
            ShrinkMode::Cycle => probe.shrink(a, b, normal_pt, pats.as_deref(), false),
            ShrinkMode::Regrow => probe.shrink(a, b, normal_pt, pats.as_deref(), true),
            ShrinkMode::Smart => probe.smart_shrink(a, b, normal_pt, pats.as_deref()),
        };
        if !ok {
            let p = &self.doc.paras[self.sel.head.para];
            return Some(if p.kind == Kind::Normal && p.has_cite() { "This paragraph is a cite line — shrink works on body text" } else { "Nothing to shrink here" });
        }
        self.checkpoint(EditKind::Other);
        self.doc.paras = probe.paras;
        None
    }

    /// Condense With Warning and Shrink (`condenseAndShrink`): the warning
    /// condense, then Shrink over the lines it made, as one undo step. When
    /// there's nothing to shrink the condense still stands.
    pub fn condense_and_shrink(&mut self, normal_pt: f32, protect: bool) -> Option<&'static str> {
        if self.locked() {
            return None;
        }
        let (a, b) = (self.sel.from(), self.sel.to());
        let mut d = self.doc.clone();
        let mid = match d.condense_with_warning(a, b, &self.warning_pause, &self.warning_resume) {
            Ok(p) => p,
            Err(e) => return Some(e),
        };
        let pats = protect.then(|| cardmirror_core::shrink::compile_protections(&self.shrink_rules));
        let (x, y) = (mid.para - 1, (mid.para + 1).min(d.paras.len() - 1));
        d.shrink(Pos::new(x, 0), Pos::new(y, d.paras[y].len()), normal_pt, pats.as_deref(), false);
        self.checkpoint(EditKind::Other);
        self.doc = d;
        self.sel = Selection::caret(self.doc.clamp(mid));
        self.moved();
        None
    }

    /// Paste and Destructively Condense (`pasteTextAndCondense`): the
    /// clipboard's text, then the merging condense over just what landed,
    /// paragraph integrity off.
    pub fn paste_condensed(&mut self, text: &str) {
        if self.locked() || text.is_empty() {
            return;
        }
        let start = self.sel.from();
        self.paste_plain(text);
        let end = self.sel.head;
        if end <= start {
            return;
        }
        // No checkpoint of its own: one undo takes back paste and condense.
        let mut d = self.doc.clone();
        if d.condense_merge_mode(start, end, false, self.heading_mode) {
            self.doc = d;
            self.sel = Selection::caret(self.doc.clamp(end));
            self.changes += 1;
        }
    }

    /// Card menu "Shrink to N pt" (`shrinkToSizeWithWarning`).
    pub fn shrink_to_size(&mut self, before: &str, after: &str, pt: f32) -> bool {
        if self.locked() {
            return false;
        }
        let mut d = self.doc.clone();
        if !d.shrink_to_size(self.sel.from(), self.sel.to(), before, after, pt) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.doc = d;
        self.sel = Selection::caret(self.doc.clamp(self.sel.from()));
        self.moved();
        true
    }

    /// Doc menu "Shrink All": Smart Shrink over the selection, else the
    /// whole document.
    pub fn shrink_all(&mut self, normal_pt: f32, protect: bool) -> bool {
        if self.locked() {
            return false;
        }
        let pats = protect.then(|| cardmirror_core::shrink::compile_protections(&self.shrink_rules));
        let mut d = self.doc.clone();
        if !d.shrink_all(self.sel.from(), self.sel.to(), normal_pt, pats.as_deref()) {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.doc = d;
        true
    }

    // ---------- card numbering ----------

    /// Toggle the number / substructure role on the cards the selection
    /// touches (`makeRoleToggle`): all already that role → none.
    pub fn toggle_num_role(&mut self, role: cardmirror_core::NumRole) -> bool {
        let cards = self.doc.cards_in(self.sel.from().para, self.sel.to().para);
        if cards.is_empty() || self.read_mode {
            return false;
        }
        let next = if cards.iter().all(|&c| self.doc.paras[c].num_role == role) { cardmirror_core::NumRole::None } else { role };
        self.checkpoint(EditKind::Other);
        for c in cards {
            self.doc.paras[c].num_role = next;
            self.doc.paras[c].touch();
        }
        true
    }

    /// Toggle "start the count over here" (`toggleNumRestart`): on the
    /// blocks a range spans (else its cards), or the cursor's block / card.
    /// Normalised to the non-default state: blocks "continue", cards "restart".
    pub fn toggle_num_restart(&mut self) -> bool {
        if self.locked() {
            return false;
        }
        let (a, b) = (self.sel.from().para, self.sel.to().para);
        let mut units: Vec<usize> = Vec::new();
        if !self.sel.is_empty() {
            units = (a..=b).filter(|&i| self.doc.paras[i].kind == Kind::Block).collect();
            if units.is_empty() {
                units = self.doc.cards_in(a, b);
            }
        } else {
            let mut i = self.sel.head.para;
            loop {
                match self.doc.paras[i].kind {
                    Kind::Block | Kind::Tag | Kind::Analytic => {
                        units.push(i);
                        break;
                    }
                    Kind::Pocket | Kind::Hat => break,
                    _ if i == 0 => break,
                    _ => i -= 1,
                }
            }
        }
        if units.is_empty() {
            return false;
        }
        let flagged = |p: &Para| if p.kind == Kind::Block { !p.num_restart } else { p.num_restart };
        let all = units.iter().all(|&u| flagged(&self.doc.paras[u]));
        self.checkpoint(EditKind::Other);
        for u in units {
            let p = &mut self.doc.paras[u];
            // Non-default: block=false (continue), card=true (restart).
            let non_default = p.kind != Kind::Block;
            p.num_restart = if all { !non_default } else { non_default };
            p.touch();
        }
        true
    }

    // ---------- comments ----------

    /// Start a thread on the selection (or the word at the cursor).
    /// Returns the new thread id.
    pub fn add_comment(&mut self, author: &str, initials: &str, text: &str) -> Option<String> {
        if self.read_only {
            return None;
        }
        let (a, b) = self.target_range();
        if a == b {
            return None;
        }
        self.checkpoint(EditKind::Other);
        let id = self.doc.next_comment_id();
        let tid = id.clone();
        self.doc.apply_marks(a, b, |m| {
            if !m.comments.contains(&tid) {
                m.comments.push(tid.clone());
                m.comments.sort();
            }
        });
        self.doc.threads.push(cardmirror_core::Thread {
            id: id.clone(),
            comments: vec![cardmirror_core::Comment {
                id: id.clone(),
                author: author.into(),
                initials: initials.into(),
                date: iso_now(),
                text: text.into(),
                kind: "human".into(),
                parent_id: None,
                resolved: false,
            }],
        });
        Some(id)
    }

    pub fn reply(&mut self, thread: &str, author: &str, initials: &str, text: &str) {
        if self.read_only {
            return;
        }
        if text.trim().is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let id = self.doc.next_comment_id();
        if let Some(t) = self.doc.threads.iter_mut().find(|t| t.id == thread) {
            let parent = t.comments.last().map(|c| c.id.clone());
            t.comments.push(cardmirror_core::Comment {
                id,
                author: author.into(),
                initials: initials.into(),
                date: iso_now(),
                text: text.into(),
                kind: "human".into(),
                parent_id: parent,
                resolved: false,
            });
        }
    }

    pub fn edit_comment(&mut self, thread: &str, comment: &str, text: &str) {
        if self.read_only {
            return;
        }
        self.checkpoint(EditKind::Typing);
        if let Some(c) = self.doc.threads.iter_mut().find(|t| t.id == thread).and_then(|t| t.comments.iter_mut().find(|c| c.id == comment)) {
            c.text = text.into();
        }
    }

    pub fn set_resolved(&mut self, thread: &str, resolved: bool) {
        if self.read_only {
            return;
        }
        self.checkpoint(EditKind::Other);
        if let Some(c) = self.doc.threads.iter_mut().find(|t| t.id == thread).and_then(|t| t.comments.first_mut()) {
            c.resolved = resolved;
        }
    }

    /// Delete a whole thread, or one reply.
    pub fn delete_comment(&mut self, thread: &str, comment: &str) {
        if self.read_only {
            return;
        }
        self.checkpoint(EditKind::Other);
        if thread == comment {
            let (s, e) = (self.doc.start(), self.doc.end());
            let t = thread.to_string();
            self.doc.apply_marks(s, e, |m| m.comments.retain(|c| *c != t));
            self.doc.threads.retain(|x| x.id != thread);
        } else if let Some(t) = self.doc.threads.iter_mut().find(|t| t.id == thread) {
            t.comments.retain(|c| c.id != comment);
        }
    }

    pub fn select_thread(&mut self, thread: &str) {
        if let Some((a, b)) = self.doc.thread_range(thread) {
            self.sel = Selection { anchor: a, head: b };
            self.scroll_to_cursor = true;
        }
    }

    /// Thread under the cursor, if any (to highlight its card in the panel).
    pub fn thread_at_cursor(&self) -> Option<String> {
        let h = self.sel.head;
        let mut at = 0;
        for r in &self.doc.paras[h.para].runs {
            let n = r.text.chars().count();
            if h.offset >= at && h.offset <= at + n && !r.marks.comments.is_empty() {
                return r.marks.comments.first().cloned();
            }
            at += n;
        }
        None
    }

    /// A table's borders and what is in its cells. The text box of the cell
    /// being typed in draws that one's text.
    fn paint_table(&mut self, ui: &Ui, painter: &egui::Painter, display: &Display, tl: &TblLayout, i: usize, o: Pos2) {
        let pal = display.palette();
        let color = |name: &str, light: u8, dark: u8| crate::chrome::override_color(name).unwrap_or(egui::Color32::from_gray(if display.doc_dark() { dark } else { light }));
        let editing = self.cell_edit.as_ref().filter(|e| e.para == i).map(|e| (e.r, e.c));
        let selected = self.cells_selected().filter(|s| s.0 == i).map(|s| s.1);
        let mut before = self.notes_before[i];
        for c in &tl.cells {
            let r = c.rect.translate(o.to_vec2());
            if c.cell.header {
                painter.rect_filled(r, 0.0, color("pmd-c-table-header-bg", 0xF0, 0x2A));
            }
            let at = r.min + cell_pad(display);
            for (k, m) in self.find.matches.iter().enumerate().filter(|(_, m)| m.para == i && m.cell == Some((c.r, c.c))) {
                for rr in range_rects(&c.galley, m.from, m.to) {
                    let current = k == self.find.current;
                    pal.find.paint(painter, rr.translate(at.to_vec2()), current, !(current && self.on_match()), true);
                }
            }
            let mut pre = 0usize;
            for p in &c.cell.paras {
                let mut k = pre;
                for run in &p.runs {
                    let n = run.text.chars().count();
                    if self.show_comments && !run.marks.comments.is_empty() {
                        let resolved = run.marks.comments.iter().all(|id| self.doc.threads.iter().any(|t| &t.id == id && t.resolved()));
                        let fill = if resolved { pal.comment.gamma_multiply(0.4) } else { pal.comment };
                        for rr in range_rects(&c.galley, k, k + n) {
                            painter.rect_filled(rr.translate(at.to_vec2()).expand2(Vec2::new(0.0, 1.0)), 0.0, fill);
                        }
                    }
                    k += n;
                }
                if display.distinguish_shading {
                    paint_dots(painter, &c.galley, &p.runs, pre, at, display, &|_, _| false);
                }
                pre += p.len() + 1;
            }
            if editing != Some((c.r, c.c)) {
                painter.galley(at, c.galley.clone(), pal.text);
            }
            let mut pre = 0usize;
            for p in &c.cell.paras {
                let line = display.box_line();
                let stroke = Stroke::new(line, crate::chrome::override_color("pmd-c-emphasis-box").unwrap_or(egui::Color32::from_rgb(0x33, 0x33, 0x33)));
                for (a, b) in display.emphasis_spans(p, None) {
                    for rr in ink_rects(&c.galley, a + pre, b + pre) {
                        painter.rect_stroke(rr.translate(at.to_vec2()).expand(line), 0.0, stroke, egui::StrokeKind::Inside);
                    }
                }
                let mut k = pre;
                for run in &p.runs {
                    let glyph = || picture_end(&c.galley, k).translate(at.to_vec2());
                    if let Some(im) = &run.image {
                        let g = glyph();
                        let (w, h) = display.image_size(im, c.rect.width() - 2.0 * cell_pad(display).x);
                        let r = Rect::from_min_max(Pos2::new(g.min.x - w, g.max.y - h), Pos2::new(g.min.x, g.max.y));
                        match self.texture(ui.ctx(), im) {
                            Some(tex) => {
                                painter.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), egui::Color32::WHITE);
                            }
                            None => {
                                painter.rect_filled(r, 2.0, pal.raw_bg);
                            }
                        }
                    }
                    if let Some(n) = &run.note {
                        let label = crate::display::next_note(&mut before, n.endnote);
                        let (font, w) = display.note_look(p.kind, &run.marks, &label);
                        let g = glyph();
                        painter.text(
                            Pos2::new(g.min.x - w + 1.0, g.min.y - font.size * 0.12),
                            egui::Align2::LEFT_TOP,
                            label,
                            font,
                            pal.link,
                        );
                    }
                    k += run.text.chars().count();
                }
                pre += p.len() + 1;
            }
            if selected.is_some_and(|(t, l, b, w)| (t..b).contains(&c.r) && (l..w).contains(&c.c)) {
                let fill = if display.doc_dark() { egui::Color32::from_rgba_unmultiplied(120, 140, 200, 89) } else { egui::Color32::from_rgba_unmultiplied(200, 200, 255, 102) };
                painter.rect_filled(r, 0.0, crate::chrome::override_color("pmd-c-table-selected-cell").unwrap_or(fill));
            }
            // Neighbours share their border.
            painter.rect_stroke(r, 0.0, Stroke::new(1.0_f32, color("pmd-c-table-border", 0x88, 0x55)), egui::StrokeKind::Middle);
        }
    }

    /// The table cell being typed in: a text box over it that shows the cell's
    /// own formatting. Tab and Shift+Tab move between cells, the up and down
    /// arrows leave by its first and last line, Esc or a click elsewhere
    /// leaves the table.
    fn type_in_cell(&mut self, ui: &mut Ui, display: &Display, origin: Pos2, elsewhere: bool, clipboard: &mut RichClipboard) {
        let Some(mut ce) = self.cell_edit.take() else { return };
        // Just entered, it takes the keyboard from the document.
        if self.locked() || (elsewhere && !ce.focus) {
            return;
        }
        let Some(p) = self.doc.paras.get(ce.para) else { return };
        let Some(g) = p.grid.clone().filter(|g| ce.r < g.rows() && ce.c < g.cols() && g.spans[ce.r][ce.c] != (0, 0)) else { return };
        let Some(tl) = self.tbl_layouts.get(&p.rev).cloned() else {
            self.cell_edit = Some(ce);
            return;
        };
        let Some(tc) = tl.cells.iter().find(|c| c.r == ce.r && c.c == ce.c) else { return };
        let rect = tc.rect.translate((origin + self.text_origin(ce.para, display).to_vec2()).to_vec2());
        // Undo, a command or a partner changed the cell.
        ce.text.clone_from(&g.text[ce.r][ce.c]);
        let id = self.cell_id();
        let pad = cell_pad(display);
        let wrap = (rect.width() - 2.0 * pad.x).max(20.0);
        let cell = tc.cell.clone();
        let mut leave = false;
        // Which cell to go to next: by reading order, or up and down.
        let (mut step, mut down) = (0isize, 0isize);
        // Shift and an arrow past the cell's edge.
        let mut out_of = None;
        let mut clip: Vec<Event> = Vec::new();
        if ui.memory(|m| m.has_focus(id)) {
            let row = |k: usize| tc.galley.layout_from_cursor(CCursor::new(k.min(ce.text.chars().count()))).row;
            let one = ce.sel.0 == ce.sel.1;
            let shift = egui::Modifiers::SHIFT;
            ui.input_mut(|i| {
                // Copying and pasting here keep formatting; the text box's own don't.
                i.events.retain(|e| {
                    let ours = matches!(e, Event::Copy | Event::Cut | Event::Paste(_));
                    if ours {
                        clip.push(e.clone());
                    }
                    !ours
                });
                if i.modifiers == shift {
                    let (k, n, r) = (ce.sel.1, ce.text.chars().count(), row(ce.sel.1));
                    let edges = [(Key::ArrowUp, r == 0, (-1, 0)), (Key::ArrowDown, r + 1 >= tc.galley.rows.len(), (1, 0)), (Key::ArrowLeft, k == 0, (0, -1)), (Key::ArrowRight, k >= n, (0, 1))];
                    out_of = edges.into_iter().find(|(key, at, _)| *at && i.consume_key(shift, *key)).map(|e| e.2);
                }
                if i.consume_key(egui::Modifiers::SHIFT, Key::Tab) {
                    step = -1;
                } else if i.consume_key(egui::Modifiers::NONE, Key::Tab) {
                    step = 1;
                } else if i.consume_key(egui::Modifiers::NONE, Key::Escape) {
                    leave = true;
                } else if one && i.modifiers.is_none() && row(ce.sel.1) == 0 && i.consume_key(egui::Modifiers::NONE, Key::ArrowUp) {
                    down = -1;
                } else if one && i.modifiers.is_none() && row(ce.sel.1) + 1 >= tc.galley.rows.len() && i.consume_key(egui::Modifiers::NONE, Key::ArrowDown) {
                    down = 1;
                }
            });
        }
        if out_of.is_some_and(|step| self.shift_out_of_cell(&ce, step)) {
            ui.memory_mut(|m| m.surrender_focus(id));
            ui.ctx().request_repaint();
            return;
        }
        if !clip.is_empty() {
            self.cell_edit = Some(ce);
            for ev in clip {
                match ev {
                    Event::Paste(t) => {
                        self.last_paste_event = ui.input(|i| i.time);
                        let rich = clipboard.clone();
                        self.paste_in_table(&t, Some(&rich));
                    }
                    _ => {
                        let cut = matches!(ev, Event::Cut);
                        let mut got = None;
                        self.in_cell(|e| {
                            let html = e.selection_html(display);
                            got = if cut { e.cut() } else { e.copy() }.map(|c| RichClipboard { html: Some(html), ..c });
                        });
                        if let Some(c) = got {
                            crate::clip::publish(ui.ctx(), &c, display);
                            *clipboard = c;
                        }
                    }
                }
            }
            // The table is laid out afresh before it is drawn again.
            ui.ctx().request_repaint();
            return;
        }
        let first = std::mem::take(&mut ce.focus);
        if first {
            let mut st = egui::text_edit::TextEditState::load(ui.ctx(), id).unwrap_or_default();
            if let Some(pt) = ce.click.take() {
                let k = tc.galley.cursor_from_pos(pt - rect.min - pad).index;
                ce.sel = (k, k);
            }
            if let Some((a, b)) = ce.drag.take() {
                let k = |pt: Pos2| tc.galley.cursor_from_pos(pt - rect.min - pad).index;
                ce.sel = (k(a), k(b));
            }
            let end = ce.text.chars().count();
            ce.sel = (ce.sel.0.min(end), ce.sel.1.min(end));
            st.cursor.set_char_range(Some(egui::text::CCursorRange::two(CCursor::new(ce.sel.0), CCursor::new(ce.sel.1))));
            st.store(ui.ctx(), id);
            ui.memory_mut(|m| m.request_focus(id));
        }
        let marks = ce.marks.clone();
        let mut layouter = |ui: &Ui, t: &dyn egui::TextBuffer, _: f32| {
            if t.as_str() == cell.text() {
                cell_galley(ui, display, &cell, wrap)
            } else {
                cell_galley(ui, display, &cell.retext(t.as_str(), marks.as_ref()), wrap)
            }
        };
        let margin = egui::Margin::ZERO;
        let mut inner = ui.new_child(egui::UiBuilder::new().max_rect(Rect::from_min_max(rect.min + pad, rect.max - pad)));
        // The page's own colors, whatever the app's theme.
        let pal = display.palette();
        let v = inner.visuals_mut();
        v.selection.bg_fill = pal.selection;
        v.text_cursor.stroke = Stroke::new(1.5_f32, pal.cursor);
        let was = ce.text.clone();
        let out = egui::TextEdit::multiline(&mut ce.text).id(id).frame(false).margin(margin).desired_width(wrap).desired_rows(1).min_size(rect.size() - 2.0 * pad).layouter(&mut layouter).show(&mut inner);
        ui.painter_at(ui.clip_rect()).rect_stroke(rect, 0.0, Stroke::new(2.0_f32, ui.visuals().selection.stroke.color), egui::StrokeKind::Inside);
        if let Some(r) = out.cursor_range {
            // In the order the selection was made.
            let sel = (r.secondary.index, r.primary.index);
            if sel != ce.sel && ce.text == was {
                ce.marks = None;
            }
            ce.sel = sel;
        }
        // A drag out of the text box goes on as a selection of cells.
        if out.response.dragged() && ce.text == was {
            let over = ui.input(|i| i.pointer.latest_pos()).and_then(|p| self.table_cell_at((p - origin).to_pos2(), display));
            if let Some((i, r, c)) = over.filter(|o| o.0 == ce.para && (o.1, o.2) != (ce.r, ce.c)) {
                self.select_cells(i, (ce.r, ce.c), (r, c));
                self.cell_drag = Some((i, ce.r, ce.c));
                self.cell_drag_from = None;
                ui.ctx().request_repaint();
                return;
            }
        }
        let mut g = Grid::clone(&g);
        if ce.text != was {
            self.checkpoint(EditKind::Typing);
            // A new line goes on in the formatting of the one before it.
            let at = cell.pos(ce.text.chars().count().min(ce.sel.1).saturating_sub(1));
            let here = ce.marks.take();
            let new = cell.retext(&ce.text, here.as_ref());
            if ce.text.chars().nth(ce.sel.1.wrapping_sub(1)) == Some('\n') {
                ce.marks = Some(here.unwrap_or_else(|| cell.paras[at.para].marks_at(at.offset)));
            }
            g.set_cell(ce.r, ce.c, new);
            ce.text.clone_from(&g.text[ce.r][ce.c]);
            self.set_table_grid(ce.para, g.clone(), false);
        }
        let (rows, cols) = (g.rows() as isize, g.cols() as isize);
        let covered = |k: isize| g.spans[(k / cols) as usize][(k % cols) as usize] == (0, 0);
        let mut k = ce.r as isize * cols + ce.c as isize;
        let by = if down != 0 { down * cols } else { step };
        if by != 0 {
            k += by;
            while (0..rows * cols).contains(&k) && covered(k) && down == 0 {
                k += by;
            }
            if (0..rows * cols).contains(&k) {
                let (r, c) = ((k / cols) as usize, (k % cols) as usize);
                let (or, oc) = g.origin(r, c);
                // Down out of a tall cell lands past it.
                if (or, oc) == (ce.r, ce.c) {
                    k = (ce.r + g.spans[ce.r][ce.c].1 as usize) as isize * cols + ce.c as isize;
                }
            }
            if (0..rows * cols).contains(&k) {
                let (r, c) = g.origin((k / cols) as usize, (k % cols) as usize);
                self.cell_edit = Some(CellEdit::new(ce.para, r, c, &g));
                ui.ctx().request_repaint();
                return;
            }
            // Off the table's end: the paragraph there.
            if down != 0 {
                let to = if down > 0 { ce.para + 1 } else { ce.para.wrapping_sub(1) };
                if let Some(p) = self.doc.paras.get(to) {
                    let at = Pos::new(to, if down > 0 { 0 } else { p.len() });
                    self.sel = Selection { anchor: at, head: at };
                    self.moved();
                }
                leave = true;
            }
        }
        if leave {
            ui.memory_mut(|m| m.surrender_focus(id));
            self.request_focus = true;
            ui.ctx().request_repaint();
        } else {
            self.cell_edit = Some(ce);
        }
    }

    fn texture(&mut self, ctx: &egui::Context, im: &Arc<cardmirror_core::Image>) -> Option<egui::TextureHandle> {
        let key = Arc::as_ptr(im) as usize;
        if let Some((_, t)) = self.textures.get(&key) {
            return t.clone();
        }
        let tex = image::load_from_memory(&im.data).ok().map(|d| {
            // The graphics card has a largest size.
            let max = ctx.input(|i| i.max_texture_side) as u32;
            let d = if d.width().max(d.height()) > max { d.thumbnail(max, max) } else { d };
            let rgba = d.to_rgba8();
            let size = [rgba.width() as usize, rgba.height() as usize];
            let ci = egui::ColorImage::from_rgba_unmultiplied(size, rgba.as_raw());
            ctx.load_texture(format!("img-{key}"), ci, egui::TextureOptions::LINEAR)
        });
        self.textures.insert(key, (im.clone(), tex.clone()));
        tex
    }

    /// The picture at or just before a caret position, as (paragraph, char offset).
    pub fn image_near(&self, p: Pos) -> Option<Pos> {
        let para = self.doc.paras.get(p.para)?;
        let mut at = 0;
        for r in &para.runs {
            let n = r.text.chars().count();
            if r.image.is_some() && (p.offset == at || p.offset == at + n) {
                return Some(Pos::new(p.para, at));
            }
            at += n;
        }
        None
    }

    /// The picture at a position from [`Editor::image_near`].
    pub fn image_at(&self, p: Pos) -> Option<Arc<cardmirror_core::Image>> {
        let para = self.doc.paras.get(p.para)?;
        let mut at = 0;
        for r in &para.runs {
            let n = r.text.chars().count();
            if at == p.offset {
                return r.image.clone();
            }
            at += n;
        }
        None
    }

    /// Set a picture's alt text (one undo step).
    pub fn set_image_alt(&mut self, p: Pos, alt: &str) -> bool {
        if self.locked() || self.image_at(p).is_none() {
            return false;
        }
        self.checkpoint(EditKind::Other);
        self.set_alt_unchecked(p, alt);
        true
    }

    pub fn set_alt_unchecked(&mut self, p: Pos, alt: &str) {
        let mut at = 0;
        let para = &mut self.doc.paras[p.para];
        for r in &mut para.runs {
            let n = r.text.chars().count();
            if at == p.offset {
                if let Some(im) = r.image.as_mut() {
                    let mut new = (**im).clone();
                    new.alt = alt.to_string();
                    *im = Arc::new(new);
                }
                break;
            }
            at += n;
        }
        para.touch();
    }

    /// Insert a picture at the cursor.
    pub fn insert_image(&mut self, img: cardmirror_core::Image) {
        if self.locked() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let at = if self.sel.is_empty() { self.sel.head } else { self.delete_selection() };
        let para = Para::new(Kind::Normal, vec![cardmirror_core::Run::image(img, Marks::default())]);
        let end = self.doc.insert_slice(at, &[para]);
        self.sel = Selection::caret(end);
        self.moved();
    }

    fn link_at(&self, p: Pos) -> Option<String> {
        let mut pos = 0;
        for r in &self.doc.paras[p.para].runs {
            let n = r.text.chars().count();
            if p.offset >= pos && p.offset < pos + n {
                return r.marks.link.clone();
            }
            pos += n;
        }
        None
    }

    fn handle_keys(&mut self, ui: &mut Ui, display: &Display, clipboard: &mut RichClipboard) {
        let events = ui.input(|i| i.events.clone());
        // egui-winit swallows Ctrl+V and only reports a Paste event when the
        // clipboard has plain text. For an HTML-only clipboard, the key's
        // release (which still arrives) with no Paste just before it means
        // "paste the HTML".
        let now = ui.input(|i| i.time);
        if events.iter().any(|e| matches!(e, Event::Paste(_))) {
            self.last_paste_event = now;
        }
        let v_released = events.iter().any(|e| matches!(e, Event::Key { key: Key::V, pressed: false, modifiers, .. } if modifiers.command && !modifiers.shift));
        if v_released && now - self.last_paste_event > 1.0 {
            let rich = clipboard.clone();
            self.paste("", Some(&rich));
        }
        let mut events = events.into_iter();
        while let Some(ev) = events.next() {
            if self.cell_sel_event(&ev, ui, display, clipboard) {
                if self.cell_edit.is_some() {
                    // It opened a cell: that cell's text box gets the rest,
                    // and must not see this one again.
                    ui.input_mut(|i| i.events = events.collect());
                    return;
                }
                continue;
            }
            match ev {
                Event::Text(t) => {
                    if self.read_mode && t == " " {
                        // In read mode Space drops (or removes) the reading marker.
                        self.toggle_reading_marker();
                    } else if !t.chars().all(|c| c.is_control()) {
                        self.type_text(&t);
                    }
                }
                Event::Ime(egui::ImeEvent::Commit(t)) => self.insert_text(&t),
                Event::Copy if self.sel.is_empty() && !self.shadow.matches.is_empty() => {
                    let c = self.shadow_copy(display);
                    crate::clip::publish(ui.ctx(), &c, display);
                    *clipboard = c;
                }
                Event::Copy => {
                    if let Some(mut c) = self.copy() {
                        c.html = Some(self.selection_html(display));
                        crate::clip::publish(ui.ctx(), &c, display);
                        *clipboard = c;
                    }
                }
                Event::Cut => {
                    let html = self.selection_html(display);
                    if let Some(mut c) = self.cut() {
                        c.html = Some(html);
                        crate::clip::publish(ui.ctx(), &c, display);
                        *clipboard = c;
                    }
                }
                Event::Paste(t) => {
                    let rich = clipboard.clone();
                    self.paste(&t, Some(&rich));
                }
                Event::Key { key, pressed: true, modifiers, .. } => self.key(key, modifiers, ui, display),
                _ => {}
            }
        }
    }

    /// The first author named by the cite under a click (`citeRunAt`).
    fn cite_author_at(&self, p: Pos) -> Option<String> {
        let runs = &self.doc.paras.get(p.para)?.runs;
        let mut spans = Vec::new();
        let mut at = 0;
        for r in runs {
            let n = r.text.chars().count();
            spans.push((at, at + n, r.marks.evidence == Some(cardmirror_core::Evidence::Cite)));
            at += n;
        }
        let hit = spans.iter().position(|s| s.2 && s.0 <= p.offset && p.offset < s.1).or_else(|| spans.iter().position(|s| s.2 && s.1 == p.offset))?;
        let (mut a, mut b) = (hit, hit);
        while a > 0 && spans[a - 1].2 {
            a -= 1;
        }
        while b + 1 < spans.len() && spans[b + 1].2 {
            b += 1;
        }
        let cite: String = runs[a..=b].iter().map(|r| r.text.as_str()).collect();
        cardmirror_core::authorsearch::authors_from_cite(&cite).into_iter().find(|w| w.chars().any(char::is_alphabetic))
    }

    /// The reading mark the caret touches, when marks are drawn as pills.
    fn mark_at(&self, p: Pos) -> Option<(usize, usize)> {
        if !self.pills {
            return None;
        }
        let mut at = 0;
        for r in &self.doc.paras.get(p.para)?.runs {
            let n = r.text.chars().count();
            if (at..=at + n).contains(&p.offset) && cardmirror_core::edit::is_marker_run(r) {
                return Some((at, at + n));
            }
            at += n;
        }
        None
    }

    fn key(&mut self, key: Key, m: Modifiers, ui: &Ui, display: &Display) {
        // Backspace and Delete beside a pill take the whole mark.
        if matches!(key, Key::Backspace | Key::Delete) && self.sel.is_empty() && !m.any() && !self.locked() {
            let h = self.sel.head;
            let back = key == Key::Backspace;
            if let Some((a, b)) = self.mark_at(h).filter(|&(a, b)| if back { h.offset > a } else { h.offset < b }) {
                self.sel = Selection { anchor: Pos::new(h.para, a), head: Pos::new(h.para, b) };
            }
        }
        // Only the very next Backspace can undo a typing aid.
        if key != Key::Backspace {
            self.ac_undo = None;
        }
        let extend = m.shift;
        // On a Mac ⌘ goes to the ends of the line and document, and Option by
        // word and paragraph; elsewhere Ctrl does the latter.
        let edge = cfg!(target_os = "macos") && m.command;
        let word = !edge && (m.ctrl || m.alt);
        let set_head = |s: &mut Self, p: Pos| {
            if extend {
                s.sel.head = p;
            } else {
                s.sel = Selection::caret(p);
            }
            s.typing_marks = None;
            s.scroll_to_cursor = true;
        };
        match key {
            Key::ArrowLeft | Key::ArrowRight if edge => {
                let p = self.row_edge(self.sel.head, key == Key::ArrowRight);
                set_head(self, p);
                self.goal_x = None;
            }
            Key::ArrowUp | Key::ArrowDown if edge => {
                let p = if key == Key::ArrowUp { self.doc.start() } else { self.doc.end() };
                set_head(self, p);
                self.goal_x = None;
            }
            Key::ArrowLeft | Key::ArrowRight | Key::ArrowUp | Key::ArrowDown if word => {
                let fwd = matches!(key, Key::ArrowRight | Key::ArrowDown);
                let line = matches!(key, Key::ArrowUp | Key::ArrowDown);
                if let Some(p) = if line { self.doc.by_paragraph(self.sel, fwd, extend) } else { self.doc.by_word(self.sel, fwd, extend) } {
                    set_head(self, p);
                    self.goal_x = None;
                }
            }
            Key::ArrowLeft => {
                let p = if !extend && !self.sel.is_empty() {
                    self.sel.from()
                } else {
                    match self.mark_at(self.sel.head) {
                        Some((a, b)) if !extend && a < self.sel.head.offset && self.sel.head.offset <= b => Pos::new(self.sel.head.para, a),
                        _ => self.prev_pos(self.sel.head),
                    }
                };
                set_head(self, p);
                self.goal_x = None;
            }
            Key::ArrowRight => {
                let p = if !extend && !self.sel.is_empty() {
                    self.sel.to()
                } else {
                    match self.mark_at(self.sel.head) {
                        Some((a, b)) if !extend && a <= self.sel.head.offset && self.sel.head.offset < b => Pos::new(self.sel.head.para, b),
                        _ => self.next_pos(self.sel.head),
                    }
                };
                set_head(self, p);
                self.goal_x = None;
            }
            Key::ArrowUp | Key::ArrowDown => {
                let p = self.vertical(self.sel.head, key == Key::ArrowDown, display);
                set_head(self, p);
            }
            Key::PageUp | Key::PageDown => {
                let down = key == Key::PageDown;
                // Selecting past the last heading takes the rest.
                let rest = extend.then(|| if down { self.doc.end() } else { self.doc.start() });
                if let Some(p) = self.doc.by_heading(self.sel.head, down).or(rest) {
                    set_head(self, p);
                    self.goal_x = None;
                }
            }
            Key::Home => {
                let p = if m.command { self.doc.start() } else { self.row_edge(self.sel.head, false) };
                set_head(self, p);
                self.goal_x = None;
            }
            Key::End => {
                let p = if m.command { self.doc.end() } else { self.row_edge(self.sel.head, true) };
                set_head(self, p);
                self.goal_x = None;
            }
            Key::Backspace => {
                if self.revert_autocorrect() {
                } else if edge {
                    // To the start of the line, or across the break before it.
                    let h = self.sel.head;
                    let start = self.row_edge(h, false);
                    self.erase(if start < h { start } else { self.prev_pos(h) });
                } else {
                    self.backspace(word);
                }
            }
            Key::Delete => self.delete_forward(word),
            // In read mode Enter drops (or removes) the reading marker.
            Key::Enter if self.read_mode && !m.any() => self.toggle_reading_marker(),
            Key::Enter => {
                self.autolink_before_cursor();
                self.enter(m.shift);
            }
            Key::Tab => self.indent(m.shift),
            Key::Escape => {
                self.shadow = Shadow::default();
            }
            Key::A if m.command => self.select_all(),
            // Command keys (undo, formatting, F3–F12 …) come through the key
            // table (keymap.rs), so they can be rebound.
            _ => {}
        }
        let _ = ui;
    }

    fn vertical(&mut self, p: Pos, down: bool, display: &Display) -> Pos {
        let (li, ci) = self.loc(p);
        let g = self.galley(li);
        let o = self.text_origin(li, display);
        let cur = CCursor::new(ci);
        let gx = self.goal_x.map(|x| x - o.x);
        let (c, hx) = if down { g.cursor_down_one_row(&cur, gx) } else { g.cursor_up_one_row(&cur, gx) };
        let x_abs = hx.map(|x| x + o.x).unwrap_or_else(|| caret_rect(&g, cur).min.x + o.x);
        self.goal_x = Some(x_abs);
        let rowi = g.layout_from_cursor(cur).row;
        let at_edge = if down { rowi + 1 >= g.rows.len() } else { rowi == 0 };
        if !at_edge {
            return self.off_emoji(self.pos_in(li, c.index));
        }
        let np = if down { self.group_end(li) + 1 } else { li.wrapping_sub(1) };
        if np >= self.doc.paras.len() {
            return if down { self.doc.end() } else { self.doc.start() };
        }
        let nl = self.lead(np);
        let ng = self.galley(nl);
        let no = self.text_origin(nl, display);
        let row = if down { 0 } else { ng.rows.len().saturating_sub(1) };
        let y = ng.rows.get(row).map(|r| r.rect().center().y).unwrap_or(0.0);
        let c = ng.cursor_from_pos(Vec2::new(x_abs - no.x, y));
        self.off_emoji(self.pos_in(nl, c.index))
    }

    fn row_edge(&self, p: Pos, end: bool) -> Pos {
        let (li, ci) = self.loc(p);
        let g = self.galley(li);
        let c = CCursor::new(ci);
        let e = if end { g.cursor_end_of_row(&c) } else { g.cursor_begin_of_row(&c) };
        self.pos_in(li, e.index)
    }
}

/// A copy of `p` with the runs inside `ranges` (whole runs) turned red, run
/// for run so the hidden flags still line up.
/// How far a card's text sits in from the page's.
const CARD_EDGE: f32 = 10.0;

/// Which of a paragraph's runs lie in `ranges`.
fn runs_in(p: &Para, ranges: &[(usize, usize)]) -> Vec<bool> {
    let mut at = 0;
    p.runs
        .iter()
        .map(|r| {
            let n = r.text.chars().count();
            let a = at;
            at += n;
            n > 0 && ranges.iter().any(|&(x, y)| x <= a && at <= y)
        })
        .collect()
}

fn redden(p: &Para, ranges: &[(usize, usize)]) -> Para {
    let mut q = p.clone();
    let mut at = 0;
    for r in &mut q.runs {
        let n = r.text.chars().count();
        if ranges.iter().any(|&(a, b)| a <= at && at + n <= b && n > 0) {
            r.marks.color = Some("FF0000".into());
        }
        at += n;
    }
    q
}

fn indent_px(p: &Para, display: &Display) -> f32 {
    p.indent as f32 / 15.0 * display.zoom
}

/// `Galley::pos_from_cursor`, plus the row's own x: epaint 0.32 leaves it
/// out, which put every caret in a centered or right-aligned paragraph
/// (pockets, hats) half a line to the right (its `cursor_from_pos` does
/// subtract it, so clicks were right).
/// Where the box held for a picture, note number or reading mark ends: on the
/// next line when that character opened one.
fn picture_end(g: &Galley, index: usize) -> Rect {
    caret_rect(g, CCursor { index, prefer_next_row: true })
}

fn caret_rect(g: &Galley, c: CCursor) -> Rect {
    let r = g.pos_from_cursor(c);
    let dx = g.rows.get(g.layout_from_cursor(c).row).map_or(0.0, |row| row.pos.x);
    r.translate(Vec2::new(dx, 0.0))
}

/// A reading mark's pill (`.pmd-marker-pill`): a flag and the time in red,
/// sitting on the line whose baseline is at `at`.
fn paint_pill(ui: &Ui, p: &egui::Painter, at: Pos2, w: f32, text: &str, display: &Display, id: Id) {
    let em = display.pill_size();
    let red = egui::Color32::from_rgb(0xFF, 0, 0);
    let time = crate::display::pill_time(text);
    let top = at.y - 1.4463 * em;
    let r = Rect::from_min_size(Pos2::new(at.x + 0.1 * em, top), Vec2::new(w - 0.35 * em, em * 1.43 + 2.0));
    p.rect(r, r.height() / 2.0, red.gamma_multiply(0.1), Stroke::new(1.0_f32, red), egui::StrokeKind::Inside);
    // The flag: a pole and its cloth, in a 16-unit square.
    let k = 0.95 * em / 16.0;
    let o = Pos2::new(r.min.x + 1.0 + 0.4 * em, r.center().y - 8.0 * k);
    let q = |x: f32, y: f32| o + Vec2::new(x, y) * k;
    p.line_segment([q(3.5, 1.5), q(3.5, 14.5)], Stroke::new(1.6 * k, red));
    for tri in [[q(4.2, 2.3), q(12.5, 2.3), q(10.5, 5.4)], [q(4.2, 2.3), q(10.5, 5.4), q(4.2, 8.5)], [q(4.2, 8.5), q(10.5, 5.4), q(12.5, 8.5)]] {
        p.add(egui::Shape::convex_polygon(tri.to_vec(), red, Stroke::NONE));
    }
    let g = p.layout_no_wrap(time.to_string(), egui::FontId::new(em, crate::chrome::bold_family()), red);
    let base = g.rows.first().and_then(|r| r.glyphs.first().map(|x| r.pos.y + x.pos.y)).unwrap_or(0.0);
    p.galley(Pos2::new(r.min.x + 1.0 + 1.6 * em, at.y - 0.348 * em - base), g, red);
    let tip = if text.starts_with("Marked at ") { format!("Marked {time} into the speech") } else { format!("Marked at {time} (clock time)") };
    ui.interact(r, id, Sense::hover()).on_hover_text(tip);
}

/// A partner's caret and selection.
#[derive(Clone, Debug, PartialEq)]
pub struct RemoteCaret {
    pub peer: String,
    pub name: String,
    pub color: egui::Color32,
    pub anchor: Pos,
    pub head: Pos,
}

/// `hsl(hue, s%, l%)` to a color (the collab cursor colors).
pub fn hsl(hue: u32, s: f32, l: f32) -> egui::Color32 {
    let c = (1.0 - (2.0 * l - 1.0).abs()) * s;
    let hp = (hue % 360) as f32 / 60.0;
    let x = c * (1.0 - (hp % 2.0 - 1.0).abs());
    let (r, g, b) = match hp as u32 {
        0 => (c, x, 0.0),
        1 => (x, c, 0.0),
        2 => (0.0, c, x),
        3 => (0.0, x, c),
        4 => (x, 0.0, c),
        _ => (c, 0.0, x),
    };
    let m = l - c / 2.0;
    let to = |v: f32| ((v + m) * 255.0).round().clamp(0.0, 255.0) as u8;
    egui::Color32::from_rgb(to(r), to(g), to(b))
}

/// Rectangles covering chars `[a, b)` of a galley, one per row.
/// The same, as tall as the letters (a browser's inline box), not the line.
/// An annotation's shape-coded underline: 0 solid, 1 dotted, 2 dashed, 3 double.
fn shape_line(p: &egui::Painter, r: Rect, shape: u8, c: egui::Color32) {
    let y = r.bottom() - 1.0;
    let st = Stroke::new(1.5_f32, c);
    match shape {
        1 | 2 => {
            let (on, off) = if shape == 1 { (1.5, 2.0) } else { (5.0, 3.0) };
            let mut x = r.left();
            while x < r.right() {
                p.line_segment([egui::pos2(x, y), egui::pos2((x + on).min(r.right()), y)], st);
                x += on + off;
            }
        }
        3 => {
            for dy in [0.0, 3.0] {
                p.line_segment([egui::pos2(r.left(), y - dy), egui::pos2(r.right(), y - dy)], Stroke::new(1.0_f32, c));
            }
        }
        _ => {
            p.line_segment([egui::pos2(r.left(), y), egui::pos2(r.right(), y)], st);
        }
    }
}

/// Background color's fill and dots under `runs`, which start at char `pre`.
fn paint_dots(painter: &egui::Painter, g: &Galley, runs: &[cardmirror_core::model::Run], pre: usize, o: Pos2, display: &Display, faded: &dyn Fn(usize, usize) -> bool) {
    let mut at = 0usize;
    for r in runs {
        let n = r.text.chars().count();
        let visible_hl = r.marks.highlight.as_deref().is_some_and(|h| !h.eq_ignore_ascii_case("white") && !h.eq_ignore_ascii_case("none"));
        if let (Some(fill), false) = (r.marks.shading.as_deref().and_then(crate::display::hex), visible_hl) {
            let light = crate::display::luma(fill) >= 0.4;
            let (fg, k) = if light { (egui::Color32::BLACK, 0.11) } else { (egui::Color32::WHITE, 0.20) };
            let mix = |a: u8, b: u8| (a as f32 * (1.0 - k) + b as f32 * k).round() as u8;
            let dot = egui::Color32::from_rgb(mix(fill.r(), fg.r()), mix(fill.g(), fg.g()), mix(fill.b(), fg.b()));
            let faded = faded(at, at + n);
            let (fill, dot) = if faded { (fill.gamma_multiply(crate::display::FADE), dot.gamma_multiply(crate::display::FADE)) } else { (fill, dot) };
            let step = 4.0 * display.zoom.max(0.5);
            for rr in range_rects(g, at + pre, at + n + pre) {
                let rr = rr.translate(o.to_vec2());
                painter.rect_filled(rr, 0.0, fill);
                let mut y = (rr.top() / step).floor() * step + step / 2.0;
                while y < rr.bottom() {
                    let mut x = (rr.left() / step).floor() * step + step / 2.0;
                    while x < rr.right() {
                        if x >= rr.left() && y >= rr.top() {
                            painter.circle_filled(egui::pos2(x, y), 0.65, dot);
                        }
                        x += step;
                    }
                    y += step;
                }
            }
        }
        at += n;
    }
}

fn ink_rects(g: &Galley, a: usize, b: usize) -> Vec<Rect> {
    let mut out = Vec::new();
    let mut at = 0;
    for row in &g.rows {
        let n = row.glyphs.len();
        let (lo, hi) = (a.max(at), b.min(at + n));
        if lo < hi {
            let ink = &row.glyphs[lo - at..hi - at];
            let up = ink.iter().map(|g| g.font_ascent.round()).fold(0.0, f32::max);
            let down = ink.iter().map(|g| g.css_descent.round()).fold(0.0, f32::max);
            let y = row.pos.y + ink[0].pos.y;
            out.push(Rect::from_min_max(Pos2::new(row.pos.x + ink[0].pos.x, y - up), Pos2::new(row.pos.x + ink[ink.len() - 1].max_x(), y + down)));
        }
        at += row.char_count_including_newline();
    }
    out
}

fn range_rects(g: &Galley, a: usize, b: usize) -> Vec<Rect> {
    let mut out = Vec::new();
    if a >= b {
        return out;
    }
    let mut start = 0;
    for row in &g.rows {
        let n = row.char_count_excluding_newline();
        let end = start + n;
        let lo = a.max(start);
        let hi = b.min(end);
        if lo < hi || (lo == hi && a <= start && b > end) {
            let x0 = row.pos.x + row.x_offset(lo - start);
            let x1 = row.pos.x + row.x_offset(hi - start);
            out.push(Rect::from_min_max(Pos2::new(x0, row.pos.y), Pos2::new(x1.max(x0 + 1.0), row.pos.y + row.size.y)));
        }
        start = end + row.char_count_including_newline() - n;
    }
    out
}

/// Current UTC time as ISO 8601 (no external date crate needed).
pub fn iso_now() -> String {
    let secs = std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_secs()).unwrap_or(0) as i64;
    let (days, rem) = (secs.div_euclid(86_400), secs.rem_euclid(86_400));
    // Civil-from-days (Howard Hinnant).
    let z = days + 719_468;
    let era = z.div_euclid(146_097);
    let doe = z - era * 146_097;
    let yoe = (doe - doe / 1460 + doe / 36_524 - doe / 146_096) / 365;
    let y = yoe + era * 400;
    let doy = doe - (365 * yoe + yoe / 4 - yoe / 100);
    let mp = (5 * doy + 2) / 153;
    let d = doy - (153 * mp + 2) / 5 + 1;
    let m = if mp < 10 { mp + 3 } else { mp - 9 };
    let y = if m <= 2 { y + 1 } else { y };
    format!("{y:04}-{m:02}-{d:02}T{:02}:{:02}:{:02}Z", rem / 3600, rem % 3600 / 60, rem % 60)
}


// ---------- paged Reading view (src/editor/reader-view.ts) ----------

pub const READER_GAP: f32 = 48.0;
pub const READER_EDGE_W: f32 = 35.2;
pub const READER_IDEAL_COL: f32 = 560.0;
pub const READER_MIN_COL: f32 = 280.0;

/// `computeReaderLayout`: as many ideal-width columns as fit, 1..3,
/// sharing the pane. Returns (count, column width).
pub fn reader_layout(pane_w: f32) -> (usize, f32) {
    let usable = (pane_w - READER_GAP * 2.0).max(READER_MIN_COL);
    let count = (((usable + READER_GAP) / (READER_IDEAL_COL + READER_GAP)).floor() as usize).clamp(1, 3);
    let col_w = ((usable - READER_GAP * (count as f32 - 1.0)) / count as f32).floor();
    (count, col_w)
}

/// Kinds kept on the same column as the first line after them.
fn keep_with_next(p: &Para) -> bool {
    matches!(p.kind, Kind::Pocket | Kind::Hat | Kind::Block | Kind::Tag | Kind::Analytic) || (p.kind == Kind::Normal && p.has_cite())
}

impl Editor {
    pub fn toggle_reader_view(&mut self) {
        self.reader_view = !self.reader_view;
        // Land on the page holding the cursor (resolved after layout).
        self.reader_page = usize::MAX;
        if !self.reader_view {
            self.scroll_to_cursor = true;
        }
    }

    fn reader_ui(&mut self, ui: &mut Ui, display: &Display, _clipboard: &mut RichClipboard) {
        let pal = display.palette();
        let rect = ui.available_rect_before_wrap();
        // The cap and its side place the pages inside the two flip lanes.
        let inner = (rect.width() - READER_EDGE_W * 2.0).max(READER_MIN_COL);
        let page = display.text_cap().max(READER_MIN_COL).min(inner);
        let shift = (inner - page) * (display.text_side() - 0.5);
        let (count, col_w) = reader_layout(rect.width() - (inner - page));
        self.wrap = col_w;
        self.ensure_layouts(ui, display, col_w);
        // The desktop's strip: the pane's height, 14 px above the text and
        // 18 below (`.pmd-reader-view .ProseMirror { padding: 14px 0 18px }`).
        let top_margin = 12.0 + 14.0;
        let col_h = (rect.height() - 8.0 - top_margin - 18.0).max(120.0);

        // ---- paginate: line-level breaks, headings kept with what follows ----
        let mut rows: Vec<(usize, usize, usize, f32)> = Vec::new();
        let (mut col, mut y) = (0usize, 0f32);
        let n = self.doc.paras.len();
        for i in 0..n {
            let l = self.layouts[i].as_ref().unwrap();
            let above = if y > 0.0 { l.above } else { 0.0 };
            if keep_with_next(&self.doc.paras[i]) && y > 0.0 {
                let own: f32 = l.rows.iter().sum::<f32>() + above;
                let next_first = (i + 1 < n)
                    .then(|| self.layouts[i + 1].as_ref().unwrap())
                    .map(|nl| nl.above + nl.rows.first().copied().unwrap_or(0.0))
                    .unwrap_or(0.0);
                if y + own + next_first > col_h {
                    col += 1;
                    y = 0.0;
                }
            }
            y += if y > 0.0 { l.above } else { 0.0 };
            // A pocket's box: 8 px padding inside a 3 px border, above and below.
            let pad = if self.doc.paras[i].kind == Kind::Pocket { 11.0 * display.zoom } else { 0.0 };
            y += pad;
            for (r, &h) in l.rows.iter().enumerate() {
                if y + h > col_h && y > 0.0 {
                    col += 1;
                    y = 0.0;
                }
                rows.push((i, r, col, y));
                y += h;
            }
            y += pad;
        }
        let pages = col / count + 1;
        self.reader_pages = pages;
        if self.reader_page == usize::MAX {
            let cp = self.sel.head.para;
            self.reader_page = rows.iter().find(|r| r.0 >= cp).map_or(0, |r| r.2 / count);
        }
        self.reader_page = self.reader_page.min(pages - 1);
        self.reader_rows = rows;

        let (_, area) = ui.allocate_space(rect.size());
        let resp = ui.interact(area, self.id, Sense::click());
        if resp.clicked() || self.request_focus {
            ui.memory_mut(|m| m.request_focus(self.id));
            self.request_focus = false;
        }
        let total_w = count as f32 * col_w + (count as f32 - 1.0) * READER_GAP;
        let left = area.center().x + shift - total_w / 2.0;
        let top = area.top() + top_margin;
        let col_x = |c: usize, page: usize| left + (c as f32 - (page * count) as f32) * (col_w + READER_GAP);

        // ---- input: flips, edge zones, wheel, caret for markers ----
        let now = ui.input(|i| i.time);
        let mut flip: i64 = 0;
        if let Some(pt) = resp.interact_pointer_pos().filter(|_| resp.clicked()) {
            if pt.x < area.left() + READER_EDGE_W {
                flip = -1;
            } else if pt.x > area.right() - READER_EDGE_W {
                flip = 1;
            } else {
                if let Some(p) = self.reader_hit(pt, display, |c| col_x(c, self.reader_page), top, count) {
                    self.sel = Selection::caret(p);
                }
            }
        }
        if resp.hovered() {
            // `WheelPager`: the larger axis of each event, so a sideways swipe
            // flips too; deltas build to 90 px, then a 220 ms cooldown makes
            // one swipe one flip.
            let d = ui.input(|i| i.raw_scroll_delta);
            let delta = if d.y.abs() >= d.x.abs() { d.y } else { d.x };
            if now - self.reader_last_flip >= 0.22 {
                self.reader_wheel += delta;
                if self.reader_wheel.abs() >= 90.0 {
                    flip = if self.reader_wheel < 0.0 { 1 } else { -1 };
                    self.reader_wheel = 0.0;
                }
            } else {
                self.reader_wheel = 0.0;
            }
        }
        if ui.memory(|m| m.has_focus(self.id)) {
            let events = ui.input(|i| i.events.clone());
            for ev in events {
                if let Event::Key { key, pressed: true, modifiers, .. } = ev {
                    match key {
                        Key::ArrowRight | Key::PageDown => flip = 1,
                        Key::ArrowLeft | Key::PageUp => flip = -1,
                        Key::Space => flip = if modifiers.shift { -1 } else { 1 },
                        Key::Home => self.reader_page = 0,
                        Key::End => self.reader_page = pages - 1,
                        Key::Z if modifiers.command => self.undo(),
                        Key::Escape => self.toggle_reader_view(),
                        _ => {}
                    }
                }
            }
        }
        let before = self.reader_page;
        if flip != 0 {
            self.reader_last_flip = now;
            self.reader_page = (self.reader_page as i64 + flip).clamp(0, pages as i64 - 1) as usize;
            // Flipping a page yourself stops Auto-Scroll.
            self.auto_scroll = None;
        }
        if ui.memory(|m| m.has_focus(self.id)) && ui.input(|i| i.key_pressed(Key::Escape)) {
            self.auto_scroll = None;
        }
        self.reader_cols = count;
        if self.auto_scroll.is_some() {
            self.auto_scroll_pages(now, ui.ctx());
        }

        // ---- paint: a flip slides to the new page in 120 ms, easing out ----
        let painter = ui.painter_at(area);
        painter.rect_filled(area, 0.0, pal.page);
        let page = self.reader_page;
        let (from, t0) = self.reader_slide;
        let mut pos = if self.reader_page != before {
            // A new flip starts from wherever the last one had got to.
            let t = ((now - t0) / 0.12).clamp(0.0, 1.0) as f32;
            let at = from + (before as f32 - from) * (1.0 - (1.0 - t).powi(3));
            self.reader_slide = (at, now);
            at
        } else {
            let t = ((now - t0) / 0.12).clamp(0.0, 1.0) as f32;
            from + (page as f32 - from) * (1.0 - (1.0 - t).powi(3))
        };
        if !self.opts.reader_motion || (pos - page as f32).abs() < 0.001 {
            pos = page as f32;
            self.reader_slide = (page as f32, t0);
        } else {
            ui.ctx().request_repaint();
        }
        let stride = count as f32 * (col_w + READER_GAP);
        let col_x = |c: usize, _page: usize| left + c as f32 * (col_w + READER_GAP) - pos * stride;
        // The text shows between the gutters only (`.pmd-reader-gutter`).
        let window = Rect::from_min_max(Pos2::new(area.left() + READER_GAP, area.top()), Pos2::new(area.right() - READER_GAP, area.bottom()));
        let (lo, hi) = (pos.floor() as usize, pos.ceil() as usize);
        let reader_rows = self.reader_rows.clone();
        let last_row: std::collections::HashMap<(usize, usize), usize> = reader_rows.iter().fold(Default::default(), |mut m, &(i, r, c, _)| {
            m.insert((i, c), r);
            m
        });
        for &(i, r, c, y) in &reader_rows {
            if c / count < lo || c / count > hi {
                continue;
            }
            let l = self.layouts[i].as_ref().unwrap();
            let (g, prefix) = (self.galley(i), l.prefix);
            let g = &g;
            let row = &g.rows[r];
            let ind = (indent_px(&self.doc.paras[i], display) + self.num_indent.get(i).copied().unwrap_or(0.0));
            let shift = match g.job.halign {
                egui::Align::Center => (col_w - ind) / 2.0,
                egui::Align::Max => col_w - ind,
                _ => 0.0,
            };
            let x = col_x(c, page) + ind + shift;
            let origin = Pos2::new(x, top + y - row.pos.y);
            let band = Rect::from_min_size(Pos2::new(col_x(c, page) - 4.0, top + y), Vec2::new(col_w + 8.0, row.size.y + 4.0)).intersect(window);
            let bp = painter.with_clip_rect(band);
            bp.galley(origin, g.clone(), pal.text);
            // The editor's decorations, line by line: a pocket's box, a hat's
            // double underline and a block's single one, emphasis boxes.
            let para = &self.doc.paras[i];
            match para.kind {
                Kind::Pocket => {
                    let first = r == 0 || !reader_rows.iter().any(|q| q.0 == i && q.1 == r - 1 && q.2 == c);
                    let last = last_row.get(&(i, c)) == Some(&r);
                    let pad = 11.0 * display.zoom;
                    let bx = Rect::from_min_max(Pos2::new(col_x(c, page), top + y - if first { pad } else { 0.0 }), Pos2::new(col_x(c, page) + col_w, top + y + row.size.y + if last { pad } else { 0.0 }));
                    let line = display.pocket_line();
                    let wp = painter.with_clip_rect(window);
                    wp.rect_filled(Rect::from_min_max(bx.left_top(), Pos2::new(bx.left() + line, bx.bottom())), 0.0, pal.border);
                    wp.rect_filled(Rect::from_min_max(Pos2::new(bx.right() - line, bx.top()), bx.right_bottom()), 0.0, pal.border);
                    if first {
                        wp.rect_filled(Rect::from_min_max(bx.left_top(), Pos2::new(bx.right(), bx.top() + line)), 0.0, pal.border);
                    }
                    if last {
                        wp.rect_filled(Rect::from_min_max(Pos2::new(bx.left(), bx.bottom() - line), bx.right_bottom()), 0.0, pal.border);
                    }
                }
                Kind::Hat | Kind::Block => {
                    let under = if para.kind == Kind::Hat && display.typo.hat_double { 2 } else { 1 };
                    crate::chrome::text_lines(&bp, origin, g, display.px(display.kind_pt(para.kind)), pal.text, crate::chrome::TextLines { under, ..Default::default() });
                }
                _ => {}
            }
            {
                let hid = self.read_mode.then(|| cardmirror_core::readmode::hidden_runs(&self.doc.paras, i, &display.read));
                let line = display.box_line();
                let stroke = Stroke::new(line, crate::chrome::override_color("pmd-c-emphasis-box").unwrap_or(egui::Color32::from_rgb(0x33, 0x33, 0x33)));
                for (a, b) in display.emphasis_spans(para, hid.as_deref()) {
                    for rr in ink_rects(g, a + prefix, b + prefix) {
                        if (rr.center().y - row.rect().center().y).abs() < row.size.y / 2.0 {
                            bp.rect_stroke(rr.translate(origin.to_vec2()).expand(line), 0.0, stroke, egui::StrokeKind::Inside);
                        }
                    }
                }
            }
            let in_row = |r: Rect| (r.center().y - row.rect().center().y).abs() < row.size.y / 2.0;
            // Misspellings on this line (the edit view's red wave).
            if self.spell.is_some() && !self.read_mode {
                for (a, b) in self.misspellings(i) {
                    for rr in range_rects(g, a + prefix, b + prefix).into_iter().filter(|r| in_row(*r)) {
                        let rr = rr.translate(origin.to_vec2());
                        let (wy, step) = (rr.bottom() - 1.0, 2.5 * display.zoom.max(0.8));
                        let mut pts = Vec::new();
                        let (mut wx, mut up) = (rr.left(), true);
                        while wx <= rr.right() {
                            pts.push(Pos2::new(wx, if up { wy - step / 2.0 } else { wy + step / 2.0 }));
                            wx += step;
                            up = !up;
                        }
                        if pts.len() > 1 {
                            painter.add(egui::Shape::line(pts, Stroke::new(1.0_f32, egui::Color32::from_rgb(0xE0, 0x30, 0x30))));
                        }
                    }
                }
            }
            // Pictures on this line, in the boxes the layout reserved.
            let mut ci = 0usize;
            let pics: Vec<(usize, Arc<cardmirror_core::Image>)> = self.doc.paras[i]
                .runs
                .iter()
                .filter_map(|run| {
                    let at = ci;
                    ci += run.text.chars().count();
                    run.image.clone().map(|im| (at, im))
                })
                .collect();
            for (at, im) in pics {
                let glyph = picture_end(g, at + prefix);
                if !in_row(glyph) {
                    continue;
                }
                let glyph = glyph.translate(origin.to_vec2());
                let (w, h) = display.image_size(&im, col_w - ind);
                let r = Rect::from_min_max(Pos2::new(glyph.min.x - w, glyph.max.y - h), Pos2::new(glyph.min.x, glyph.max.y));
                match self.texture(ui.ctx(), &im) {
                    Some(tex) => {
                        painter.image(tex.id(), r, Rect::from_min_max(Pos2::ZERO, Pos2::new(1.0, 1.0)), egui::Color32::WHITE);
                    }
                    None => {
                        painter.rect_filled(r, 2.0, pal.raw_bg);
                        painter.text(r.center(), egui::Align2::CENTER_CENTER, format!("[{}]", im.content_type), egui::FontId::proportional(12.0), pal.muted);
                    }
                }
            }
            // Caret, so a marker lands where you clicked.
            if i == self.sel.head.para && ui.memory(|m| m.has_focus(self.id)) {
                let cr = caret_rect(g, CCursor::new(self.sel.head.offset + prefix));
                if (cr.center().y - row.rect().center().y).abs() < row.size.y / 2.0 {
                    let cr = cr.translate(origin.to_vec2());
                    painter.line_segment([cr.left_top(), cr.left_bottom()], Stroke::new(1.5_f32, pal.cursor));
                }
            }
        }
        // Keep the text of the pages either side, ready to flip to.
        let near = |c: usize| c / count + 1 >= lo && c / count <= hi + 1;
        let mut shown = reader_rows.iter().filter(|r| near(r.2)).map(|r| r.0);
        if let Some(a) = shown.next() {
            let b = shown.last().unwrap_or(a);
            self.trim_galleys(a, b);
        }
        // Opaque gutters, the page indicator (`.pmd-reader-page-indicator`)
        // and the edge flip buttons, shown while the pointer is over the view.
        let t = crate::chrome::tokens_ui(ui);
        painter.rect_filled(Rect::from_min_max(area.min, Pos2::new(window.left(), area.bottom())), 0.0, pal.page);
        painter.rect_filled(Rect::from_min_max(Pos2::new(window.right(), area.top()), area.max), 0.0, pal.page);
        let label = format!("{} / {}", page + 1, pages);
        let g = painter.layout_no_wrap(label, egui::FontId::proportional(11.52), t.text_faint);
        let pill = Rect::from_center_size(Pos2::new(area.center().x, area.bottom() - 6.4 - (g.size().y + 3.2) / 2.0), g.size() + Vec2::new(16.0, 3.2));
        painter.rect_filled(pill, 9.6, pal.page);
        painter.galley(pill.center() - g.size() / 2.0, g, t.text_faint);
        if resp.hovered() || ui.rect_contains_pointer(area) {
            let hp = ui.input(|i| i.pointer.hover_pos());
            for (lane, glyph, enabled) in [
                (Rect::from_min_max(area.min, Pos2::new(area.left() + 35.2, area.bottom())), "\u{2039}", page > 0),
                (Rect::from_min_max(Pos2::new(area.right() - 35.2, area.top()), area.max), "\u{203a}", page + 1 < pages),
            ] {
                if !enabled {
                    continue;
                }
                let over = hp.is_some_and(|p| lane.contains(p));
                if over {
                    painter.rect_filled(lane, 0.0, t.hover);
                }
                painter.text(lane.center(), egui::Align2::CENTER_CENTER, glyph, egui::FontId::proportional(25.6), if over { t.text } else { t.text_faint });
            }
        }
    }

    /// Position under a click in the Reading view: the nearest line in the
    /// clicked column (clicks between paragraphs still place the caret).
    fn reader_hit(&self, pt: Pos2, display: &Display, col_x: impl Fn(usize) -> f32, top: f32, count: usize) -> Option<Pos> {
        let page = self.reader_page;
        let mut best: Option<(f32, usize, usize, usize, f32)> = None;
        for &(i, r, c, y) in &self.reader_rows {
            if c / count != page {
                continue;
            }
            let x0 = col_x(c);
            if pt.x < x0 - READER_GAP / 2.0 || pt.x > x0 + self.wrap + READER_GAP / 2.0 {
                continue;
            }
            let h = *self.layouts[i].as_ref()?.rows.get(r)?;
            let (t, b) = (top + y, top + y + h);
            let d = if pt.y < t { t - pt.y } else if pt.y > b { pt.y - b } else { 0.0 };
            if best.is_none_or(|bb| d < bb.0) {
                best = Some((d, i, r, c, y));
            }
        }
        let (_, i, r, c, y) = best?;
        let l = self.layouts[i].as_ref()?;
        let g = self.galley(i);
        let row = g.rows.get(r)?;
        let x0 = col_x(c);
        let ind = (indent_px(&self.doc.paras[i], display) + self.num_indent.get(i).copied().unwrap_or(0.0));
        let shift = match l.halign {
            egui::Align::Center => (self.wrap - ind) / 2.0,
            egui::Align::Max => self.wrap - ind,
            _ => 0.0,
        };
        let dy = (pt.y - top - y).clamp(0.0, row.size.y - 1.0);
        let local = Vec2::new(pt.x - (x0 + ind + shift), row.pos.y + dy);
        let cc = g.cursor_from_pos(local);
        Some(self.off_emoji(Pos::new(i, cc.index.saturating_sub(l.prefix).min(self.doc.paras[i].len()))))
    }
}

#[cfg(test)]
mod reader_tests {
    use super::reader_layout;

    #[test]
    fn layouts_follow_their_paragraphs_when_others_come_and_go() {
        use crate::editor::*;
        let ctx = egui::Context::default();
        ctx.set_fonts(crate::fonts::load(None, None).defs);
        let display = Display::default();
        let lay = |e: &mut Editor| {
            let _ = ctx.run(Default::default(), |ctx| {
                egui::CentralPanel::default().show(ctx, |ui| e.ensure_layouts(ui, &display, 400.0));
            });
            e.tops.clone()
        };
        let mut paras = Vec::new();
        for i in 0..30 {
            paras.push(Para::text_para([Kind::Block, Kind::Tag, Kind::Normal][i % 3], &format!("paragraph {i} {}", "word ".repeat(i))));
        }
        let mut e = Editor::new(Doc::new(paras), Id::new("realign"));
        lay(&mut e);
        // A mark no real layout has, to tell reused ones by.
        let mark = |e: &mut Editor| e.layouts.iter_mut().flatten().for_each(|l| l.size.x = -1.0);
        let reused = |e: &Editor| e.layouts.iter().flatten().filter(|l| l.size.x == -1.0).count();
        type Edit = fn(&mut Editor);
        let edits: [(&str, Edit, usize); 7] = [
            ("Enter near the top", |e| { e.sel = Selection::caret(Pos::new(2, 4)); e.enter(false) }, 29),
            ("a heading at the top", |e| e.insert_blocks_before(0, &[Para::text_para(Kind::Pocket, "New")]), 30),
            ("typing", |e| { e.sel = Selection::caret(Pos::new(5, 1)); e.insert_text("x") }, 31),
            ("a section moved", |e| { e.place_sections(&[e.doc.section_range(4)], 20, false); }, 25),
            ("a section deleted", |e| { e.sel = Selection { anchor: Pos::new(3, 0), head: Pos::new(9, 0) }; e.backspace(false) }, 20),
            ("undo", |e| e.undo(), 20),
            ("redo", |e| e.redo(), 20),
        ];
        for (what, edit, least) in edits {
            mark(&mut e);
            edit(&mut e);
            let tops = lay(&mut e);
            assert!(reused(&e) >= least, "{what}: only {} of {} layouts reused", reused(&e), e.doc.paras.len());
            let fresh = lay(&mut Editor::new(e.doc.clone(), Id::new("fresh")));
            assert_eq!(tops, fresh, "{what}: every paragraph sits where a fresh layout puts it");
        }
        // The space above a paragraph follows the one before it.
        e.sel = Selection::caret(Pos::new(6, 0));
        e.set_kind(Kind::Pocket);
        assert_eq!(lay(&mut e), lay(&mut Editor::new(e.doc.clone(), Id::new("fresh"))));
    }

    #[test]
    fn column_plan_matches_the_ts_layout() {
        // computeReaderLayout(paneW, 0): 1..3 columns of ~560px with 48px gaps.
        assert_eq!(reader_layout(700.0).0, 1);
        assert_eq!(reader_layout(1300.0).0, 2);
        assert_eq!(reader_layout(2200.0).0, 3);
        assert_eq!(reader_layout(5000.0).0, 3);
        let (c, w) = reader_layout(1300.0);
        assert_eq!((c, w), (2, ((1300.0 - 96.0 - 48.0) / 2.0_f32).floor()));
    }
}

fn now_ms() -> f64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map(|d| d.as_millis() as f64).unwrap_or(0.0)
}

#[cfg(test)]
mod paste_tests {
    use super::*;
    use cardmirror_core::{Kind, Para};

    /// The X clipboard's text/html reaches the paste code (run with
    /// CM_X11_CLIP=1 while `xclip -t text/html` serves a Word sample).
    #[test]
    fn reads_html_from_the_system_clipboard() {
        if std::env::var("CM_X11_CLIP").is_err() {
            return;
        }
        let html = arboard::Clipboard::new().unwrap().get().html().unwrap();
        let paras = cardmirror_core::html_paste::convert(&html);
        assert_eq!(paras.first().map(|p| p.kind), Some(Kind::Tag), "{html}");
    }

    #[test]
    fn formatting_in_a_table_cell_acts_on_what_is_selected_there() {
        let g = Grid::plain(vec![vec!["one two".into(), "x".into()]]);
        let mut e = Editor::new(Doc::new(vec![Para::text_para(Kind::Normal, "before"), Para::table(None, None, g)]), egui::Id::new("t"));
        assert!(!e.in_cell(|_| {}));
        e.enter_cell(1, 0, 0);
        e.cell_edit.as_mut().unwrap().sel = (4, 7);
        assert!(e.run_on_shadow(|e| e.toggle_mark(|m| m.bold, |m, on| m.bold = on)));
        let runs = |e: &Editor| e.table_grid(1).unwrap().cell(0, 0).paras[0].runs.iter().map(|r| (r.text.clone(), r.marks.bold)).collect::<Vec<_>>();
        assert_eq!(runs(&e), [("one ".to_string(), false), ("two".to_string(), true)]);
        assert_eq!((e.doc.paras.len(), e.doc.paras[0].text().as_str(), e.undo.len()), (2, "before", 1));
        // With nothing selected it is for the text typed next.
        e.cell_edit.as_mut().unwrap().sel = (0, 0);
        e.in_cell(|e| e.toggle_mark(|m| m.italic, |m, on| m.italic = on));
        assert!(e.cell_edit.as_ref().unwrap().marks.as_ref().is_some_and(|m| m.italic));
        assert_eq!(e.undo.len(), 1);
        e.undo();
        assert_eq!(runs(&e), [("one two".to_string(), false)]);
    }

    #[test]
    fn smart_paste_inserts_converted_paragraphs() {
        let mut e = Editor::new(Doc::new(vec![Para::text_para(Kind::Normal, "")]), egui::Id::new("t"));
        let html = r#"<meta content="Microsoft Word"><body><h4>Tag</h4><p><span class=x style="font-weight:bold;font-size:13pt">Cite 24</span> quals</p><p>body</p></body>"#;
        e.paste_paras(&cardmirror_core::html_paste::convert(html));
        let kinds: Vec<Kind> = e.doc.paras.iter().map(|p| p.kind).collect();
        assert_eq!(kinds, vec![Kind::Tag, Kind::Normal, Kind::Normal]);
        assert!(e.doc.paras[1].has_cite());
        e.undo();
        assert_eq!(e.doc.plain_text(), "");
    }
}

#[cfg(test)]
mod autocorrect_tests {
    use super::*;
    use cardmirror_core::{Kind, Para};

    #[test]
    fn the_caret_takes_a_joined_emoji_as_one() {
        // a, thumbs up in a skin tone, the US flag, b
        let text = "a\u{1F44D}\u{1F3FD}\u{1F1FA}\u{1F1F8}b";
        let mut e = Editor::new(Doc::new(vec![Para::text_para(Kind::Normal, text)]), egui::Id::new("emoji"));
        let at = |o| Pos::new(0, o);
        assert_eq!([0, 1, 3, 5].map(|o| e.next_pos(at(o)).offset), [1, 3, 5, 6]);
        assert_eq!([6, 5, 3, 1].map(|o| e.prev_pos(at(o)).offset), [5, 3, 1, 0]);
        assert_eq!(e.off_emoji(at(2)), at(3));
        e.sel = Selection::caret(at(5));
        e.backspace(false);
        assert_eq!(e.doc.paras[0].text(), "a\u{1F44D}\u{1F3FD}b");
        e.sel = Selection::caret(at(1));
        e.delete_forward(false);
        assert_eq!(e.doc.paras[0].text(), "ab");
    }

    #[test]
    fn typing_aids_fire_and_backspace_restores() {
        let mut e = Editor::new(Doc::new(vec![Para::text_para(Kind::Tag, "")]), egui::Id::new("t"));
        e.autocorrect.smart_quotes = true;
        e.autocorrect.custom_dash = true;
        e.autocorrect.auto_capitalize = true;
        e.autocorrect.link_urls = true;
        for c in "warming".chars() {
            e.type_text(&c.to_string());
        }
        e.type_text(" ");
        assert_eq!(e.doc.paras[0].text(), "Warming ");
        assert!(e.revert_autocorrect());
        assert_eq!(e.doc.paras[0].text(), "warming ");
        for c in "a--".chars() {
            e.type_text(&c.to_string());
        }
        e.type_text("-");
        assert!(e.doc.paras[0].text().ends_with("a\u{2014}"));
        assert!(e.revert_autocorrect());
        assert!(e.doc.paras[0].text().ends_with("a---"));
        e.type_text(" ");
        e.type_text("\"");
        assert!(e.doc.paras[0].text().ends_with("\u{201c}"));
        for c in " https://x.org".chars() {
            e.type_text(&c.to_string());
        }
        e.type_text(" ");
        assert!(e.doc.paras[0].runs.iter().any(|r| r.text == "https://x.org" && r.marks.link.as_deref() == Some("https://x.org")));
    }
}

#[cfg(test)]
mod color_tool_tests {
    use super::*;
    use cardmirror_core::{Kind, Para, Run};

    fn card() -> Editor {
        let hl = Marks { highlight: Some("cyan".into()), ..Default::default() };
        let cite = Marks { evidence: Some(Evidence::Cite), ..Default::default() };
        let doc = Doc::new(vec![
            Para::text_para(Kind::Tag, "Tag"),
            Para::new(Kind::Normal, vec![Run::new("Smith 24", cite)]),
            Para::new(Kind::Normal, vec![Run::new("read", hl), Run::plain(" this")]),
            Para::text_para(Kind::Tag, "Next"),
            Para::text_para(Kind::Normal, "body"),
        ]);
        Editor::new(doc, egui::Id::new("t"))
    }

    #[test]
    fn rehighlight_lasts_only_while_the_unhighlight_is_undoable() {
        let mut e = card();
        e.sel = Selection::caret(Pos::new(2, 1));
        assert!(!e.offers_rehighlight());
        assert!(e.unhighlight_card());
        assert!(e.offers_rehighlight());
        // Type elsewhere in the card, then rehighlight.
        e.sel = Selection::caret(Pos::new(2, 9));
        e.insert_text("x");
        assert!(e.rehighlight_card());
        assert_eq!(e.doc.paras[2].runs.iter().find(|r| r.text == "read").and_then(|r| r.marks.highlight.clone()).as_deref(), Some("cyan"));
        // Undo the unhighlight: nothing to rehighlight afterwards.
        let mut e = card();
        e.sel = Selection::caret(Pos::new(2, 1));
        e.unhighlight_card();
        e.undo();
        e.unhighlight_card();
        e.undo();
        e.insert_text("y");
        assert!(!e.offers_rehighlight());
    }

    #[test]
    fn send_lands_between_cards_or_at_the_end() {
        let mut e = card();
        let sent = vec![Para::text_para(Kind::Tag, "Sent"), Para::text_para(Kind::Normal, "s")];
        e.sel = Selection::caret(Pos::new(2, 2)); // late in the first card
        e.send_paras(&sent, false);
        assert_eq!(e.doc.paras[3].text(), "Sent", "after the card, not inside it");
        e.sel = Selection::caret(Pos::new(0, 0));
        e.send_paras(&sent, true);
        assert_eq!(e.doc.paras.last().unwrap().text(), "s");
        e.undo();
        assert_eq!(e.doc.paras.last().unwrap().text(), "body");
    }

    #[test]
    fn previous_cite_and_extract_are_one_undo_step() {
        let mut e = card();
        e.sel = Selection::caret(Pos::new(4, 4));
        assert_eq!(e.copy_previous_cite(), None);
        assert_eq!(e.doc.paras[5].text(), "Smith 24");
        assert_eq!(e.sel.head, Pos::new(5, 8));
        e.undo();
        assert_eq!(e.doc.paras.len(), 5);
        e.sel = Selection { anchor: Pos::new(2, 0), head: Pos::new(2, 4) };
        assert_eq!(e.extract_card(), "Extracted to a new card below.");
        assert_eq!(e.doc.paras[3].text(), "Tag");
        assert_eq!(e.doc.paras[5].text(), "read");
        assert_eq!(e.sel, Selection { anchor: Pos::new(2, 0), head: Pos::new(2, 4) }, "selection kept");
    }

    #[test]
    fn pens_and_no_color() {
        let mut e = card();
        e.sel = Selection { anchor: Pos::new(2, 0), head: Pos::new(2, 9) };
        e.toggle_highlight(None);
        assert!(e.doc.paras[2].runs.iter().all(|r| r.marks.highlight.is_none()));
        e.shading_pen = Some("ffff00".into());
        assert!(e.paint_toggle(true, Some("ffff00")));
        assert!(e.doc.paras[2].runs.iter().all(|r| r.marks.shading.as_deref() == Some("FFFF00")));
        let (c, msg) = {
            e.sel = Selection::caret(Pos::new(1, 2));
            e.matching_cite_cards().unwrap()
        };
        assert_eq!(msg, "Copied 1 card with this cite.");
        assert_eq!(c.paras.len(), 3);
    }
}

#[cfg(test)]
mod cleanup_tests {
    use super::*;
    use cardmirror_core::{Kind, Para, Run};

    fn card(body: &str) -> Editor {
        let doc = Doc::new(vec![Para::text_para(Kind::Tag, "Tag"), Para::text_para(Kind::Normal, body), Para::text_para(Kind::Tag, "Next")]);
        Editor::new(doc, egui::Id::new("t"))
    }

    #[test]
    fn repair_splits_marks_undoes_and_indents_on_exit() {
        let mut e = card("First part. Second part. Third part.");
        e.sel = Selection::caret(Pos::new(1, 2));
        e.repair_open().unwrap();
        e.repair_query("part");
        assert_eq!(e.repair.as_ref().unwrap().matches.len(), 3);
        assert!(!e.repair_confirm(false), "needs exactly one match");
        e.repair_query("second");
        assert!(e.repair_confirm(true));
        assert_eq!(e.doc.paras[2].text(), "Second part. Third part.");
        assert_eq!(e.repair.as_ref().unwrap().designated, vec![2]);
        e.repair_query("Third");
        assert!(e.repair_confirm(false));
        assert_eq!(e.doc.paras[3].text(), "Third part.");
        e.repair_undo();
        assert_eq!(e.doc.paras[2].text(), "Second part. Third part.");
        e.repair_query("Third");
        e.repair_confirm(false);
        e.repair_close();
        assert!(e.repair.is_none());
        assert_eq!((e.doc.paras[1].indent, e.doc.paras[2].indent, e.doc.paras[3].indent), (0, 720, 0), "only the final extent is indented");
        // Not in a card.
        let mut e = Editor::new(Doc::new(vec![Para::text_para(Kind::Normal, "x")]), egui::Id::new("t"));
        assert!(e.repair_open().is_err());
    }

    #[test]
    fn ctrl_k_unlinks_or_asks() {
        let mut e = card("see the site now");
        e.sel = Selection { anchor: Pos::new(1, 4), head: Pos::new(1, 13) };
        assert_eq!(e.toggle_link(), None);
        let req = e.link_request.take().unwrap();
        assert_eq!((req.text.as_str(), req.from, req.to), ("the site", Pos::new(1, 4), Pos::new(1, 12)), "trailing space trimmed out");
        e.apply_link(&req, "the site", "https://x.org");
        assert!(e.doc.paras[1].runs.iter().any(|r| r.text == "the site" && r.marks.link.is_some()));
        e.sel = Selection::caret(Pos::new(1, 6));
        assert_eq!(e.toggle_link(), None);
        assert!(e.doc.paras[1].runs.iter().all(|r| r.marks.link.is_none()));
        e.sel = Selection::caret(Pos::new(1, 1));
        assert!(e.toggle_link().is_some(), "no link at the cursor");
        let mut e = card("nytimes.com");
        e.sel = Selection { anchor: Pos::new(1, 0), head: Pos::new(1, 11) };
        e.toggle_link();
        assert_eq!(e.link_request.unwrap().href, "https://nytimes.com");
    }

    #[test]
    fn underline_bridges_to_an_underlined_neighbor() {
        let ul = Marks { evidence: Some(Evidence::Underline), ..Default::default() };
        let mut e = Editor::new(Doc::new(vec![Para::new(Kind::Normal, vec![Run::new("aa", ul), Run::plain(" bb")])]), egui::Id::new("t"));
        e.sel = Selection { anchor: Pos::new(0, 3), head: Pos::new(0, 5) };
        e.toggle_evidence(Evidence::Underline);
        assert_eq!(e.doc.paras[0].runs.len(), 1, "the space between is underlined too");
        let mut e2 = Editor::new(Doc::new(vec![Para::new(Kind::Normal, vec![Run::new("aa", Marks { evidence: Some(Evidence::Underline), ..Default::default() }), Run::plain(" bb")])]), egui::Id::new("t"));
        e2.gap_bridge = false;
        e2.sel = Selection { anchor: Pos::new(0, 3), head: Pos::new(0, 5) };
        e2.toggle_evidence(Evidence::Underline);
        assert_eq!(e2.doc.paras[0].runs.len(), 3);
    }
}

/// The paintbrush's strip key: Alt, or Control on a Mac (Option-drag moves
/// windows there).
fn strip_key_held(ui: &Ui) -> bool {
    ui.input(|i| if cfg!(target_os = "macos") { i.modifiers.ctrl } else { i.modifiers.alt })
}

#[cfg(test)]
mod round_tests {
    use super::*;

    #[test]
    fn heading_navigation_and_current_heading() {
        let t = |k: Kind, s: &str| Para::text_para(k, s);
        let doc = Doc::new(vec![t(Kind::Pocket, "P"), t(Kind::Block, "B"), t(Kind::Tag, "T1"), t(Kind::Normal, "b1"), t(Kind::Tag, "T2"), t(Kind::Normal, "b2"), t(Kind::Block, "B2")]);
        let mut e = Editor::new(doc, egui::Id::new("nav"));
        e.sel = Selection::caret(Pos::new(3, 1));
        assert!(e.go_to_heading(Kind::Tag, true));
        assert_eq!(e.sel.head, Pos::new(4, 0));
        assert!(e.go_to_heading(Kind::Tag, false));
        assert_eq!(e.sel.head, Pos::new(2, 0));
        assert!(!e.go_to_heading(Kind::Pocket, true), "none after");
        // Alt+A on card body selects the card.
        e.sel = Selection::caret(Pos::new(5, 0));
        assert!(e.select_current_heading());
        assert_eq!((e.sel.from(), e.sel.to()), (Pos::new(4, 0), Pos::new(5, 2)));
        // Delete Current Heading on the block line takes its section.
        e.sel = Selection::caret(Pos::new(1, 0));
        assert!(e.delete_current_heading());
        assert_eq!(e.doc.paras.iter().map(|p| p.text()).collect::<Vec<_>>(), ["P", "B2"]);
    }
}

#[cfg(test)]
mod similar_tests {
    use super::*;
    use cardmirror_core::similar::StyleSel;
    use cardmirror_core::Run;

    fn doc() -> Doc {
        let ul = Marks { evidence: Some(Evidence::Underline), ..Default::default() };
        Doc::new(vec![
            Para::text_para(Kind::Tag, "Tag one"),
            Para::new(Kind::Normal, vec![Run::new("plain ", Marks::default()), Run::new("read", ul.clone()), Run::new(" tail ", Marks::default())]),
            Para::text_para(Kind::Tag, "Tag two"),
            Para::new(Kind::Normal, vec![Run::new("more ", Marks::default()), Run::new("again", ul)]),
        ])
    }

    #[test]
    fn select_similar_then_format_all_as_one_undo() {
        let d = Display::default();
        let mut e = Editor::new(doc(), egui::Id::new("sim"));
        e.sel = Selection::caret(Pos::new(1, 8));
        assert_eq!(e.select_similar(&d), None);
        assert_eq!(e.shadow.matches, vec![(Pos::new(1, 6), Pos::new(1, 10)), (Pos::new(3, 5), Pos::new(3, 10))]);
        // F11 over both matches, untrimmed, in one step; the shadow stays.
        assert!(e.run_on_shadow(|e| {
            e.paint_toggle(false, Some("yellow"));
        }));
        assert!(e.doc.paras[1].runs.iter().any(|r| r.text == "read" && r.marks.highlight.as_deref() == Some("yellow")));
        assert!(e.doc.paras[3].runs.iter().any(|r| r.text == "again" && r.marks.highlight.as_deref() == Some("yellow")));
        assert_eq!(e.shadow.matches.len(), 2);
        assert_eq!(e.sel, Selection::caret(Pos::new(1, 8)));
        e.undo();
        assert!(e.doc.paras.iter().flat_map(|p| &p.runs).all(|r| r.marks.highlight.is_none()), "one undo reverts every match");
        assert_eq!(e.sel, Selection::caret(Pos::new(1, 8)), "undo keeps the caret");
        // A click in a match keeps it; a click elsewhere dismisses.
        let mut e = Editor::new(doc(), egui::Id::new("sim2"));
        e.sel = Selection::caret(Pos::new(1, 8));
        e.select_similar(&d);
        e.sel = Selection::caret(Pos::new(3, 7));
        e.shadow_follow_selection(&d);
        assert!(!e.shadow.matches.is_empty());
        e.sel = Selection::caret(Pos::new(0, 2));
        e.shadow_follow_selection(&d);
        assert!(!e.shadow.is_active());
        // An ordinary edit dismisses too.
        e.sel = Selection::caret(Pos::new(1, 8));
        e.select_similar(&d);
        e.insert_text("x");
        assert!(!e.shadow.is_active());
    }

    #[test]
    fn scoped_flow_and_style_instances() {
        let d = Display::default();
        let mut e = Editor::new(doc(), egui::Id::new("sim3"));
        // Select the first card, run it: waits for a click inside.
        e.sel = Selection { anchor: Pos::new(0, 0), head: Pos::new(1, 16) };
        assert!(e.select_similar(&d).is_some());
        assert!(e.shadow.awaiting && e.sel.is_empty());
        e.sel = Selection::caret(Pos::new(1, 8));
        e.shadow_follow_selection(&d);
        assert_eq!(e.shadow.matches, vec![(Pos::new(1, 6), Pos::new(1, 10))], "only inside the scope");
        // Right-click Tag: every tag inside the sticky scope.
        assert!(e.select_all_of_style(StyleSel::Block(Kind::Tag)));
        assert_eq!(e.shadow.matches, vec![(Pos::new(0, 0), Pos::new(0, 7))]);
        // Same-style re-press scrubs size off the covered tags.
        e.shadow = Shadow::default();
        e.doc.paras[2].runs[0].marks.size = Some(30);
        e.doc.paras[2].indent = 720;
        assert!(e.select_all_of_style(StyleSel::Block(Kind::Tag)));
        assert!(e.reapply_on_shadow(Kind::Tag));
        assert_eq!((e.doc.paras[2].indent, e.doc.paras[2].runs[0].marks.size), (0, None));
        // Copy with nothing selected copies every match.
        let mut e = Editor::new(doc(), egui::Id::new("sim4"));
        e.sel = Selection::caret(Pos::new(1, 8));
        e.select_similar(&d);
        let c = e.shadow_copy(&d);
        assert_eq!(c.text, "read\nagain");
        assert!(c.html.unwrap().contains("pmd-underline"));
    }
}

#[cfg(test)]
mod shrink_tests {
    use super::*;
    use cardmirror_core::Run;

    #[test]
    fn condense_and_shrink_and_paste_condensed() {
        let mut e = Editor::new(
            Doc::new(vec![Para::text_para(Kind::Tag, "Tag"), Para::text_para(Kind::Normal, "one"), Para::text_para(Kind::Normal, "two")]),
            egui::Id::new("cs"),
        );
        e.sel = Selection { anchor: Pos::new(1, 0), head: Pos::new(2, 3) };
        assert_eq!(e.condense_and_shrink(11.0, true), None);
        let t: Vec<String> = e.doc.paras.iter().map(|p| p.text()).collect();
        assert_eq!(t, ["Tag", "[PARAGRAPH INTEGRITY PAUSES]", "one two", "[PARAGRAPH INTEGRITY RESUMES]"]);
        assert_eq!(e.doc.paras[2].runs[0].marks.size, Some(16), "shrunk to 8 pt");
        assert_eq!(e.doc.paras[1].runs[0].marks.size, Some(22), "the marker kept at normal");
        e.undo();
        assert_eq!(e.doc.paras.len(), 3, "one undo step");
        // Paste and condense: the pasted lines become one paragraph.
        let mut p = Editor::new(Doc::new(vec![Para::text_para(Kind::Tag, "Tag"), Para::new(Kind::Normal, vec![Run::plain("")])]), egui::Id::new("pc"));
        p.sel = Selection::caret(Pos::new(1, 0));
        p.paste_condensed("first line\nsecond line\nthird");
        assert_eq!(p.doc.paras.iter().map(|x| x.text()).collect::<Vec<_>>(), ["Tag", "first line second line third"]);
        p.undo();
        assert_eq!(p.doc.paras[1].text(), "");
    }
}

#[cfg(test)]
mod pieces_tests {
    use super::*;

    #[test]
    fn ctrl_clicks_build_and_trim_a_multi_piece_selection() {
        let mut e = Editor::new(Doc::new(vec![Para::text_para(Kind::Tag, "Tag"), Para::text_para(Kind::Normal, "alpha beta gamma delta"), Para::text_para(Kind::Normal, "second para")]), egui::Id::new("dp"));
        // An existing selection becomes the first piece; a click adds a word.
        e.sel = Selection { anchor: Pos::new(1, 0), head: Pos::new(1, 5) };
        e.disc_click(Pos::new(1, 13), 1, vec![(e.sel.from(), e.sel.to())]);
        assert_eq!(e.shadow.matches.len(), 2);
        assert!(e.shadow.selection_look && e.sel.is_empty());
        // A triple click adds the paragraph.
        let base = e.shadow.matches.clone();
        e.disc_click(Pos::new(2, 2), 3, base);
        assert_eq!(e.shadow.matches.last(), Some(&(Pos::new(2, 0), Pos::new(2, 11))));
        // Clicking a picked word takes its piece out.
        let base = e.shadow.matches.clone();
        e.disc_click(Pos::new(1, 2), 1, base);
        assert_eq!(e.shadow.matches.len(), 2);
        assert!(e.shadow.matches.iter().all(|&(a, _)| a != Pos::new(1, 0)));
        // A drag after a double click snaps to whole words.
        assert_eq!(e.disc_range(Pos::new(1, 2), Some(Pos::new(1, 8)), 2).0, Pos::new(1, 0));
        // Format commands act on every piece; copy takes them all.
        assert!(e.run_on_shadow(|e| e.toggle_mark(|m| m.bold, |m, on| m.bold = on)));
        assert!(e.doc.paras[2].runs.iter().all(|r| r.marks.bold));
        let c = e.shadow_copy(&Display::default());
        assert_eq!(c.text.lines().count(), 2);
        // Removing the last piece clears the shadow and leaves the caret.
        let one = vec![e.shadow.matches[0]];
        e.disc_click(e.shadow.matches[0].0, 1, one);
        assert!(!e.shadow.is_active());
    }
}

#[cfg(test)]
mod table_tests {
    use super::*;

    #[test]
    fn a_picture_is_found_and_takes_alt_text_in_one_undo_step() {
        let img = cardmirror_core::Image { data: vec![1, 2, 3], content_type: "image/png".into(), width_emu: 0, height_emu: 0, alt: String::new() };
        let mut p = Para::text_para(Kind::Normal, "ab");
        p.runs.push(cardmirror_core::Run::image(img, Marks::default()));
        let mut e = Editor::new(Doc::new(vec![p]), egui::Id::new("t"));
        // A click at either side of the picture finds it; one in the text doesn't.
        assert_eq!(e.image_near(Pos::new(0, 2)), Some(Pos::new(0, 2)));
        assert_eq!(e.image_near(Pos::new(0, 3)), Some(Pos::new(0, 2)));
        assert_eq!(e.image_near(Pos::new(0, 1)), None);
        assert!(e.set_image_alt(Pos::new(0, 2), "a map"));
        assert_eq!(e.image_at(Pos::new(0, 2)).unwrap().alt, "a map");
        assert!(!e.set_image_alt(Pos::new(0, 0), "x"));
        e.undo();
        assert_eq!(e.image_at(Pos::new(0, 2)).unwrap().alt, "");
    }

    #[test]
    fn insert_edit_and_save_a_table() {
        let mut e = Editor::new(Doc::new(vec![Para::text_para(Kind::Normal, "")]), egui::Id::new("t"));
        let i = e.insert_table(3, 3).unwrap();
        assert_eq!(e.table_grid(i).unwrap().rows(), 3);
        let mut g = e.table_grid(i).unwrap();
        g.text[1][2] = "hello".into();
        g.insert_row(3);
        assert!(e.set_table_grid(i, g, true));
        assert_eq!(e.table_grid(i).unwrap().text[1][2], "hello");
        let bytes = cardmirror_core::native::serialize_native(&e.doc, "test");
        let back = cardmirror_core::native::parse_native(&bytes).unwrap();
        let t = back.doc.paras.iter().find(|p| p.kind == Kind::Raw).unwrap();
        assert_eq!((t.table.len(), t.table[1][2].as_str()), (4, "hello"));
        e.undo();
        assert!(e.table_grid(i).is_none() || e.table_grid(i).unwrap().rows() == 3);
    }

    fn a_doc() -> Editor {
        let p = |k, t: &str| Para::text_para(k, t);
        Editor::new(
            Doc::new(vec![p(Kind::Block, "Block"), p(Kind::Tag, "Tag one"), p(Kind::Normal, "A longer body"), p(Kind::Tag, "Tag two"), p(Kind::Normal, "Body two")]),
            egui::Id::new("t"),
        )
    }

    #[test]
    fn a_send_takes_whole_cards_and_shows_them() {
        let mut e = a_doc();
        e.sel = Selection { anchor: Pos::new(2, 2), head: Pos::new(2, 8) };
        assert_eq!(e.take_unit().iter().map(|p| p.text()).collect::<Vec<_>>(), ["Tag one", "A longer body"]);
        assert_eq!((e.sel.from(), e.sel.to()), (Pos::new(1, 0), Pos::new(2, 13)));
        assert_eq!(e.heading_text(), "Block");
        // A bare cursor stays where it is.
        e.sel = Selection::caret(Pos::new(4, 3));
        assert_eq!(e.take_unit().len(), 2);
        assert_eq!(e.sel, Selection::caret(Pos::new(4, 3)));
        // Each piece of a split selection brings its card, once.
        e.sel = Selection::caret(Pos::new(0, 0));
        e.shadow.matches = vec![(Pos::new(2, 0), Pos::new(2, 8)), (Pos::new(2, 9), Pos::new(2, 12)), (Pos::new(4, 0), Pos::new(4, 4))];
        assert_eq!(e.take_unit().len(), 4);
    }

    #[test]
    fn a_link_is_changed_and_removed_whole() {
        let mut e = a_doc();
        let (a, b) = (Pos::new(2, 2), Pos::new(2, 8));
        e.set_link(a, b, " https://example.com ");
        assert_eq!(e.link_run(Pos::new(2, 4)).map(|(a, b, h)| (a, b, h)), Some((2, 8, "https://example.com".into())));
        e.set_link(a, b, "");
        assert!(e.link_run(Pos::new(2, 4)).is_none());
        e.undo();
        assert!(e.link_run(Pos::new(2, 4)).is_some());
    }

    #[test]
    fn a_note_is_read_and_deleted() {
        let mut e = a_doc();
        e.sel = Selection::caret(Pos::new(2, 2));
        e.insert_note(false);
        let at = e.open_note.take().unwrap().pos;
        e.set_note_text(at, "hi");
        assert_eq!(e.note_at(at).unwrap().plain_text(), "hi");
        assert!(e.note_at(Pos::new(2, 0)).is_none());
        e.delete_note(at);
        assert!(e.note_at(at).is_none());
        assert_eq!(e.doc.paras[2].text(), "A longer body");
    }

    #[test]
    fn a_card_keeps_its_own_margins() {
        use crate::display::Place::{InCard, Loose};
        let d = Display::default();
        let p = |k| Para::text_para(k, "x");
        let (below, above) = (|k| d.space_below(k), |k| d.space_above(k));
        // Into a card, and out of one, both margins count.
        assert_eq!(para_gap(&d, &p(Kind::Block), &p(Kind::Tag), Loose, Loose), below(Kind::Block) + above(Kind::Tag));
        assert_eq!(para_gap(&d, &p(Kind::Normal), &p(Kind::Block), InCard, Loose), below(Kind::Normal) + above(Kind::Block));
        // Inside one, and between loose lines, the larger does.
        assert_eq!(para_gap(&d, &p(Kind::Tag), &p(Kind::Normal), Loose, InCard), below(Kind::Tag).max(above(Kind::Normal)));
        assert_eq!(para_gap(&d, &p(Kind::Hat), &p(Kind::Block), Loose, Loose), below(Kind::Hat).max(above(Kind::Block)));
    }
}
