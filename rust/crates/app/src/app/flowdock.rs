//! The flow dock (`flow-dock.ts`): a policy flow along the bottom of the
//! window, under the documents.
//!
//! - Its blue bar drags to resize it, and has the buttons a document's bar
//!   has. While the flow has the keyboard, the outline becomes its tab list
//!   and the ribbon's styles become the flow's.
//! - There is one flow at a time, shared by every window (all in this
//!   process); each window keeps its own [`View`] of it: whether it is open,
//!   how tall, which tab, the selection.
//! - It saves as .xlsx. Until it has a file it is kept in `native-flow.json`
//!   in the app's data folder, with the presets and recent flows.
//! - The flow can be the speech doc: ` then sends the card at the cursor of a
//!   document into it.

use std::collections::HashMap;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use cardmirror_core::flowdoc::{self as fd, find, ops, receive, xlsx, Arrow, Cell, CellPos, FlowDoc, Mark, Range, Sheet, Side, MAX_ROWS};
use eframe::egui::{self, pos2, vec2, Color32, FontFamily, FontId, Key, Modifiers, Pos2, Rect, RichText, Sense, Stroke, StrokeKind, Vec2};
use serde::{Deserialize, Serialize};
use serde_json::{json, Value};

use super::App;
use crate::chrome::{self, Tokens};
use crate::flowsession::{Event, Session, Status};

mod view;

/// Minimized: only the blue bar shows.
const BAR_PX: f32 = 28.0;
const MIN_OPEN_PX: f32 = 120.0;
const DEFAULT_OPEN_PX: f32 = 300.0;
const UNDO_LIMIT: usize = 200;
/// Keys 2 to 9 in the New flow pop-up (1 is the blank flow).
const MAX_PRESETS: usize = 8;
const UNNAMED: &str = "Untitled flow";
/// How close to a cell's edge the + shows.
const GAP_PX: f32 = 6.0;
/// How far a tab has to be pulled before it moves.
const TAB_DRAG_PX: f32 = 12.0;
const ADD_ROWS_H: f32 = 34.0;

/// Settings → Flow.
#[derive(Clone, Serialize, Deserialize)]
#[serde(default)]
pub struct FlowSettings {
    /// New flows start with Inherency / Harms / Solvency, not Adv 1 to 3.
    pub stock_issues: bool,
    /// Which speeches a new flow has: "policy", "pf" or "custom".
    pub format: String,
    pub custom_columns: String,
    pub aff: String,
    pub neg: String,
    pub font_size: u32,
    pub row_height: u32,
    pub mono: bool,
    pub row_numbers: bool,
    pub section_titles: bool,
    pub autosave: bool,
}

impl Default for FlowSettings {
    fn default() -> Self {
        FlowSettings { stock_issues: false, format: "policy".into(), custom_columns: String::new(), aff: "#2563eb".into(), neg: "#16a34a".into(), font_size: 13, row_height: 26, mono: false, row_numbers: true, section_titles: true, autosave: true }
    }
}

impl FlowSettings {
    /// A blank flow with the tabs and speeches chosen here.
    fn blank(&self) -> FlowDoc {
        FlowDoc::with_columns(self.stock_issues, fd::columns_for_format(&self.format, &self.custom_columns))
    }

    fn color(&self, aff: bool) -> Color32 {
        let (v, or) = if aff { (&self.aff, 0x2563eb) } else { (&self.neg, 0x16a34a) };
        let n = u32::from_str_radix(v.trim_start_matches('#'), 16).unwrap_or(or);
        Color32::from_rgb((n >> 16) as u8, (n >> 8) as u8, n as u8)
    }
}

/// `color-mix(in srgb, a pct, b)`.
fn mix(a: Color32, b: Color32, pct: f32) -> Color32 {
    let m = |x: u8, y: u8| (x as f32 * pct + y as f32 * (1.0 - pct)).round() as u8;
    Color32::from_rgb(m(a.r(), b.r()), m(a.g(), b.g()), m(a.b(), b.b()))
}

#[derive(Clone)]
struct Preset {
    id: String,
    name: String,
    doc: FlowDoc,
}

#[derive(Clone)]
pub(super) struct RecentFlow {
    pub(super) path: PathBuf,
    pub(super) name: String,
    pub(super) at: u64,
}

/// A flow being worked on: the shared one, or a preset being made.
struct Open {
    doc: FlowDoc,
    name: Option<String>,
    path: Option<PathBuf>,
    dirty: bool,
    autosave: bool,
    /// Another app made the file: ask before saving over it.
    foreign: bool,
    /// Each change as the flow before and after it.
    undo: Vec<(Arc<FlowDoc>, Arc<FlowDoc>)>,
    redo: Vec<(Arc<FlowDoc>, Arc<FlowDoc>)>,
}

impl Open {
    fn new(doc: FlowDoc, name: Option<String>, path: Option<PathBuf>, autosave: bool) -> Self {
        Open { doc, name, path, dirty: false, autosave, foreign: false, undo: Vec::new(), redo: Vec::new() }
    }

    fn title(&self) -> String {
        self.name.as_deref().map_or(UNNAMED.into(), |n| strip_xlsx(n).to_string())
    }
}

fn strip_xlsx(n: &str) -> &str {
    if n.len() > 5 && n.is_char_boundary(n.len() - 5) && n[n.len() - 5..].eq_ignore_ascii_case(".xlsx") { &n[..n.len() - 5] } else { n }
}

struct PresetEdit {
    win: u64,
    id: String,
    start: Vec<Sheet>,
    /// How the dock was in that window.
    back: Mode,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) enum Mode {
    /// As the shared flow is: hidden with none, else shrunk to its bar.
    Auto,
    Min,
    Open,
    Max,
}

struct Edit {
    row: usize,
    col: usize,
    text: String,
    /// Started by typing, so the arrow keys leave the cell.
    typed: bool,
    original: String,
    indent: u8,
    had_indent: u8,
    /// The text box hasn't been given the keyboard yet.
    fresh: bool,
}

#[derive(Default)]
struct Find {
    open: bool,
    focus: bool,
    query: String,
    case: bool,
    word: bool,
    list: bool,
    matches: Vec<find::Match>,
    current: usize,
}

/// One window's view of the flow.
struct View {
    mode: Mode,
    height: f32,
    /// The flow has the keyboard.
    focused: bool,
    show_tabs: bool,
    zoom: i32,
    sheet: String,
    anchor: CellPos,
    head: CellPos,
    edit: Option<Edit>,
    /// Drawing an arrow, and where it starts once the first click landed.
    drawing: bool,
    draw_from: Option<(f64, f64)>,
    find: Find,
    /// Bring the selected cell into view.
    reveal: bool,
    take_focus: bool,
    rename: Option<(String, bool)>,
    tab_rename: Option<(String, String, bool)>,
    tab_drag: Option<(String, f32, bool)>,
    add_rows: String,
    /// The selection a drag is growing.
    selecting: bool,
    resize_from: Option<(f32, f32)>,
    /// The share of the grid's width the row numbers took when last drawn.
    gutter: f64,
}

impl Default for View {
    fn default() -> Self {
        View {
            mode: Mode::Auto,
            height: DEFAULT_OPEN_PX,
            focused: false,
            show_tabs: true,
            zoom: 100,
            sheet: String::new(),
            anchor: CellPos::default(),
            head: CellPos::default(),
            edit: None,
            drawing: false,
            draw_from: None,
            find: Find::default(),
            reveal: false,
            take_focus: false,
            rename: None,
            tab_rename: None,
            tab_drag: None,
            add_rows: "100".into(),
            selecting: false,
            resize_from: None,
            gutter: 0.0,
        }
    }
}

impl View {
    fn range(&self) -> Range {
        Range::new(self.anchor, self.head)
    }

    /// Select one cell.
    fn select(&mut self, p: CellPos) {
        (self.anchor, self.head) = (p, p);
    }

    /// Go to a tab's first usable cell.
    fn home_on(&mut self, id: &str, col: usize) {
        self.sheet = id.to_string();
        self.select(CellPos::new(0, col));
    }

    fn shown(&self) -> bool {
        matches!(self.mode, Mode::Open | Mode::Max)
    }
}

/// What to do once the open flow's unsaved changes are dealt with.
#[derive(Clone)]
enum Then {
    Close,
    Start(Box<FlowDoc>),
    Pick,
    Path(PathBuf),
    Join(String),
}

enum Ask {
    NewFlow,
    /// Unsaved changes: save, save as, don't save, or cancel.
    Unsaved(Then),
    Foreign,
    DeleteTab(String),
    DeletePreset(String),
    DiscardPreset,
    NamePreset(String),
    JoinCode(String),
    Share,
    StopSharing,
}

/// What the dock wants the app to do.
enum Act {
    Say(String),
    Jump(String),
    Copy(String),
    /// Join the flow with this share code.
    Join(String),
    /// The flow became the speech doc: no document is.
    TakeSpeech,
}

#[derive(Default)]
pub(super) struct FlowDock {
    flow: Option<Open>,
    preset: Option<(PresetEdit, Open)>,
    views: HashMap<u64, View>,
    presets: Vec<Preset>,
    pub(super) recents: Vec<RecentFlow>,
    /// The flow is the speech document.
    pub(super) speech: bool,
    ask: Option<(u64, Ask)>,
    /// The pop-up's text box hasn't been given the keyboard yet.
    ask_fresh: bool,
    session: Option<Session>,
    /// The share code to rejoin after a relaunch, and whether this computer
    /// started it.
    coflow: Option<(String, bool)>,
    /// Try the relay again then (a relaunch while offline).
    rejoin_at: f64,
    /// Joining from the pop-up, not rejoining.
    joining: bool,
    autosave_at: Option<f64>,
    store_at: Option<f64>,
    acts: Vec<Act>,
}

fn store_path() -> Option<PathBuf> {
    eframe::storage_dir("CardMirror").map(|d| d.join("native-flow.json"))
}

fn now_ms() -> u64 {
    std::time::SystemTime::now().duration_since(std::time::UNIX_EPOCH).map_or(0, |d| d.as_millis() as u64)
}

fn default_file_name() -> String {
    chrono::Local::now().format("Flow %Y-%m-%d.xlsx").to_string()
}

impl FlowDock {
    /// The flow, presets and recents as they were at the last quit.
    pub(super) fn load() -> Self {
        let mut d = FlowDock::default();
        if let Some(v) = store_path().and_then(|p| std::fs::read(p).ok()).and_then(|b| serde_json::from_slice::<Value>(&b).ok()) {
            d.read_json(&v);
        }
        d
    }

    /// The flow, presets and recents from `json`'s shape.
    fn read_json(&mut self, v: &Value) {
        let d = self;
        (d.flow, d.coflow) = (None, None);
        d.presets.clear();
        d.recents.clear();
        let text = |v: &Value, k: &str| v[k].as_str().map(str::to_string);
        let on = |v: &Value, k: &str| v[k] == true;
        let f = &v["flow"];
        if let Some(doc) = FlowDoc::from_json(&f["doc"]) {
            d.flow = Some(Open { dirty: on(f, "dirty"), foreign: on(f, "foreign"), ..Open::new(doc, text(f, "fileName"), text(f, "handle").map(PathBuf::from), on(f, "autosave")) });
            d.coflow = f["coflow"]["code"].as_str().map(|c| (c.to_string(), on(&f["coflow"], "host")));
        }
        for p in v["presets"].as_array().into_iter().flatten() {
            if let (Some(id), Some(name), Some(doc)) = (text(p, "id"), text(p, "name"), FlowDoc::from_json(&p["doc"])) {
                d.presets.push(Preset { id, name, doc });
            }
        }
        d.presets.truncate(MAX_PRESETS);
        for r in v["recents"].as_array().into_iter().flatten() {
            if let (Some(path), Some(name)) = (text(r, "path"), text(r, "name")) {
                d.recents.push(RecentFlow { path: path.into(), name, at: r["at"].as_f64().unwrap_or(0.0) as u64 });
            }
        }
    }

    /// Put `json`'s shape in place of what is here. The open flow, with its
    /// undo history and views, stays when it is the same one.
    pub(super) fn take_json(&mut self, v: &Value) {
        if self.json() == *v {
            return;
        }
        let mut next = FlowDock::default();
        next.read_json(v);
        (self.presets, self.recents) = (next.presets, next.recents);
        self.store_at = Some(0.0);
        let core = |f: &Option<Open>| f.as_ref().map(|f| (f.doc.to_json(), f.path.clone(), f.dirty));
        if core(&self.flow) == core(&next.flow) {
            return;
        }
        // (A preset being made has its own draft and stays.)
        self.leave_sharing();
        (self.flow, self.coflow) = (next.flow, next.coflow);
        self.speech &= self.flow.is_some();
        self.autosave_at = self.flow.as_ref().filter(|f| f.dirty && f.autosave && f.path.is_some()).map(|_| 0.0);
        let making = self.preset.as_ref().map(|(p, _)| p.win);
        for (w, v) in &mut self.views {
            if Some(*w) != making {
                *v = View { height: v.height, show_tabs: v.show_tabs, zoom: v.zoom, ..View::default() };
            }
        }
    }

    /// Cells being typed in count as typed.
    pub(super) fn finish_edits(&mut self) {
        for w in self.views.keys().copied().collect::<Vec<_>>() {
            self.commit(w);
        }
    }

    /// The flow, presets and recents, in the Electron app's shapes.
    pub(super) fn json(&self) -> Value {
        let flow = self.flow.as_ref().map(|f| {
            let coflow = self.coflow.as_ref().map(|(c, h)| json!({ "code": c, "host": h }));
            json!({ "doc": f.doc.to_json(), "fileName": f.name, "handle": f.path, "dirty": f.dirty, "autosave": f.autosave, "foreign": f.foreign, "coflow": coflow })
        });
        let presets: Vec<Value> = self.presets.iter().map(|p| json!({ "id": p.id, "name": p.name, "doc": p.doc.to_json() })).collect();
        let recents: Vec<Value> = self.recents.iter().map(|r| json!({ "path": r.path, "name": r.name, "at": r.at })).collect();
        json!({ "flow": flow, "presets": presets, "recents": recents })
    }

    pub(super) fn store(&mut self) {
        self.store_at = None;
        let Some(p) = store_path() else { return };
        if let Some(d) = p.parent() {
            let _ = std::fs::create_dir_all(d);
        }
        let _ = crate::persist::write_atomic(&p, self.json().to_string().as_bytes());
    }

    fn view(&mut self, win: u64) -> &mut View {
        self.views.entry(win).or_default()
    }

    fn editing_preset(&self, win: u64) -> bool {
        self.preset.as_ref().is_some_and(|(p, _)| p.win == win)
    }

    /// The flow this window shows: the shared one, or the preset it's making.
    fn open(&self, win: u64) -> Option<&Open> {
        match &self.preset {
            Some((p, o)) if p.win == win => Some(o),
            _ => self.flow.as_ref(),
        }
    }

    fn open_mut(&mut self, win: u64) -> Option<&mut Open> {
        match &mut self.preset {
            Some((p, o)) if p.win == win => Some(o),
            _ => self.flow.as_mut(),
        }
    }

    fn say(&mut self, m: impl Into<String>) {
        self.acts.push(Act::Say(m.into()));
    }

    /// The flow has the keyboard in this window.
    pub(super) fn focused(&self, win: u64) -> bool {
        self.views.get(&win).is_some_and(|v| v.focused)
    }

    /// The outline gives way to the flow's tabs.
    pub(super) fn shows_tabs(&self, win: u64) -> bool {
        self.open(win).is_some() && self.views.get(&win).is_some_and(|v| v.focused && v.show_tabs && v.shown())
    }

    /// The zoom the status bar shows while the flow has the keyboard.
    pub(super) fn zoom(&self, win: u64) -> Option<i32> {
        self.views.get(&win).filter(|v| v.focused).map(|v| v.zoom)
    }

    /// Zoom by `delta`, or back to 100 (None). False: zoom the document.
    pub(super) fn zoom_by(&mut self, win: u64, delta: Option<i32>) -> bool {
        match self.views.get_mut(&win).filter(|v| v.focused) {
            Some(v) => {
                v.zoom = delta.map_or(100, |d| v.zoom + d).clamp(50, 200);
                true
            }
            None => false,
        }
    }

    fn unfocus(&mut self, win: u64) {
        self.commit(win);
        let v = self.view(win);
        v.focused = false;
        v.find.open = false;
        v.drawing = false;
        v.draw_from = None;
    }

    /// The view's tab exists and its selection is on it.
    fn settle_view(&mut self, win: u64) {
        let Some(doc) = self.open(win).map(|o| &o.doc) else { return };
        let cols = doc.cols();
        let (id, rows) = match self.views.get(&win).and_then(|v| doc.sheet(&v.sheet)) {
            Some(s) => (None, s.rows),
            None => (Some((doc.active().id.clone(), doc.first_column(doc.active().side))), doc.active().rows),
        };
        let v = self.view(win);
        if let Some((id, col)) = id {
            v.home_on(&id, col);
            v.edit = None;
        }
        for p in [&mut v.anchor, &mut v.head] {
            p.row = p.row.min(rows - 1);
            p.col = p.col.min(cols - 1);
        }
    }

    // ---- changes ----

    /// Change this window's tab of the flow, as one undo step.
    fn change(&mut self, win: u64, f: impl FnOnce(&mut Sheet)) {
        self.change_doc(win, |d| f(d.active_mut()));
    }

    fn change_doc(&mut self, win: u64, f: impl FnOnce(&mut FlowDoc)) {
        let sheet = self.view(win).sheet.clone();
        let Some(o) = self.open_mut(win) else { return };
        o.doc.active_sheet = sheet;
        let before = o.doc.clone();
        f(&mut o.doc);
        let now = o.doc.active_sheet.clone();
        if before.sheets != o.doc.sheets || before.columns != o.doc.columns {
            o.undo.push((Arc::new(before), Arc::new(o.doc.clone())));
            if o.undo.len() > UNDO_LIMIT {
                o.undo.remove(0);
            }
            o.redo.clear();
            self.touched(win);
        }
        self.view(win).sheet = now;
        self.settle_view(win);
    }

    /// The flow changed: it is unsaved, and others are told.
    fn touched(&mut self, win: u64) {
        let preset = self.editing_preset(win);
        let Some(o) = self.open_mut(win) else { return };
        o.dirty = true;
        if preset {
            return;
        }
        self.store_at.get_or_insert(0.0);
        self.autosave_at = Some(0.0);
        if let (Some(s), Some(o)) = (&mut self.session, &self.flow) {
            s.local_changed(&o.doc);
        }
    }

    /// The bar's button in a Public Forum flow: switch who speaks first.
    fn switch_order(&mut self, win: u64) {
        self.commit(win);
        let gutter = self.view(win).gutter;
        let was = self.open(win).and_then(|o| o.doc.pf_first());
        self.change_doc(win, |d| d.swap_pf_order(gutter));
        let only = self.editing_preset(win).then_some(win);
        self.follow_order(was, only);
    }

    /// The speaking order may have been switched (here, by undo or by someone
    /// else): keep each window's selection and the cell being typed in on the
    /// speech they were on. `only`: a preset is open in just one window.
    fn follow_order(&mut self, was: Option<Side>, only: Option<u64>) {
        let now = match only {
            Some(w) => self.open(w).and_then(|o| o.doc.pf_first()),
            None => self.flow.as_ref().and_then(|f| f.doc.pf_first()),
        };
        if was.is_none() || now.is_none() || was == now {
            return;
        }
        let making = self.preset.as_ref().map(|(p, _)| p.win);
        for (w, v) in &mut self.views {
            if only.map_or(making == Some(*w), |o| o != *w) {
                continue;
            }
            for c in [&mut v.anchor.col, &mut v.head.col].into_iter().chain(v.edit.as_mut().map(|e| &mut e.col)) {
                *c = fd::swap_pf_column(*c);
            }
        }
    }

    fn undo(&mut self, win: u64, redo: bool) {
        let (preset, gutter) = (self.editing_preset(win), self.view(win).gutter);
        let Some(o) = self.open_mut(win) else { return };
        let Some((b, a)) = (if redo { o.redo.pop() } else { o.undo.pop() }) else { return };
        let (from, to) = if redo { (&a, &b) } else { (&b, &a) };
        let was = o.doc.pf_first();
        o.doc = ops::revert_change(&o.doc, from, to, gutter);
        if redo { &mut o.undo } else { &mut o.redo }.push((b, a));
        self.follow_order(was, preset.then_some(win));
        self.touched(win);
        self.settle_view(win);
    }

    // ---- editing a cell ----

    fn begin_edit(&mut self, win: u64, typed: Option<&str>) {
        self.commit(win);
        let Some(doc) = self.open(win).map(|o| &o.doc) else { return };
        let Some(v) = self.views.get(&win) else { return };
        let Some(sheet) = doc.sheet(&v.sheet) else { return };
        let CellPos { row, col } = v.head;
        let had = sheet.cell(row, col).cloned().unwrap_or_default();
        // Something new under a hat starts indented.
        let indent = if had.text.is_empty() && sheet.under_hat(row, col) { had.indent.max(1) } else { had.indent };
        // Typing on a written cell adds to it rather than wiping it.
        let text = match typed {
            None => had.text.clone(),
            Some(t) if had.text.is_empty() => t.to_string(),
            Some(" ") => format!("{} ", had.text),
            Some(t) => format!("{} {t}", had.text),
        };
        let v = self.view(win);
        v.anchor = v.head;
        v.reveal = true;
        v.edit = Some(Edit { row, col, text, typed: typed.is_some(), original: had.text, indent, had_indent: had.indent, fresh: true });
    }

    fn commit(&mut self, win: u64) {
        let Some(e) = self.views.get_mut(&win).and_then(|v| v.edit.take()) else { return };
        let text = e.text.trim_end().to_string();
        if text != e.original || (!text.is_empty() && e.indent != e.had_indent) {
            self.change(win, |s| {
                s.set_text(e.row, e.col, &text);
                if let Some(c) = s.cells.get_mut(&(e.row, e.col)).filter(|_| !text.is_empty()) {
                    c.indent = e.indent;
                }
            });
        }
    }

    /// How many speech columns the flow in this window has.
    fn cols(&self, win: u64) -> usize {
        self.open(win).map_or(1, |o| o.doc.cols())
    }

    /// Move the selected cell; walking off the bottom grows the tab.
    fn move_to(&mut self, win: u64, row: isize, col: isize, extend: bool) {
        let cols = self.cols(win);
        let p = CellPos::new((row.max(0) as usize).min(MAX_ROWS - 1), (col.max(0) as usize).min(cols - 1));
        let id = self.view(win).sheet.clone();
        if let Some(s) = self.open_mut(win).and_then(|o| o.doc.sheets.iter_mut().find(|s| s.id == id)) {
            if p.row + 2 >= s.rows && s.rows < MAX_ROWS {
                s.rows = (s.rows + 20).min(MAX_ROWS);
            }
        }
        let v = self.view(win);
        v.head = p;
        if !extend {
            v.anchor = p;
        }
        v.reveal = true;
        self.settle_view(win);
    }

    // ---- the selection's commands ----

    fn run_mark(&mut self, win: u64, mark: Option<Mark>) {
        self.commit(win);
        let r = self.view(win).range();
        self.change(win, |s| {
            s.with_hats(r, |s| match mark {
                Some(m) => s.toggle_mark(r, m),
                None => s.clear_marks(r),
            })
        });
    }

    /// The ribbon's own B, I, U and S, while the flow has the keyboard.
    pub(super) fn ribbon_mark(&mut self, win: u64, id: &str) -> bool {
        let mark = match id {
            "toggleBold" => Mark::Bold,
            "toggleItalic" => Mark::Italic,
            "applyUnderline" => Mark::Underline,
            "toggleStrikethrough" => Mark::Strike,
            _ => return false,
        };
        let ours = self.focused(win);
        if ours {
            self.run_mark(win, Some(mark));
        }
        ours
    }

    fn insert_cell(&mut self, win: u64) {
        self.commit(win);
        let r = self.view(win).range();
        self.change(win, |s| s.insert_cells(r.r1, r.c1, r.c2));
        let v = self.view(win);
        (v.anchor, v.head) = (CellPos::new(r.r1, r.c1), CellPos::new(r.r1, r.c2));
    }

    fn move_selection(&mut self, win: u64, down: bool) {
        self.commit(win);
        let r = self.view(win).range();
        let mut moved = false;
        self.change(win, |s| moved = s.move_cells(r, down));
        if moved {
            let v = self.view(win);
            for p in [&mut v.anchor, &mut v.head] {
                p.row = if down { p.row + 1 } else { p.row - 1 };
            }
            v.reveal = true;
            self.settle_view(win);
        }
    }

    fn step_tab(&mut self, win: u64, back: bool) {
        let Some(doc) = self.open(win).map(|o| &o.doc) else { return };
        let n = doc.sheets.len();
        let at = doc.sheets.iter().position(|s| Some(&s.id) == self.views.get(&win).map(|v| &v.sheet)).unwrap_or(0);
        let id = doc.sheets[(at + if back { n - 1 } else { 1 }) % n].id.clone();
        self.go_to_tab(win, &id);
    }

    fn go_to_tab(&mut self, win: u64, id: &str) {
        if self.view(win).sheet == id {
            return;
        }
        self.commit(win);
        let Some(col) = self.open(win).and_then(|o| Some(o.doc.first_column(o.doc.sheet(id)?.side))) else { return };
        let v = self.view(win);
        v.home_on(id, col);
        v.reveal = true;
    }

    fn toggle_drawing(&mut self, win: u64) {
        self.commit(win);
        let v = self.view(win);
        v.drawing = !v.drawing;
        v.draw_from = None;
        v.take_focus = true;
        if v.drawing {
            self.say("Click where the arrow starts, then where it ends. Esc cancels.");
        }
    }

    pub(super) fn set_speech(&mut self, win: u64, on: bool) {
        if !self.editing_preset(win) && (!on || self.flow.is_some()) {
            self.speech = on;
            if on {
                self.acts.push(Act::TakeSpeech);
            }
        }
    }

    fn jump_from(&mut self, win: u64, p: CellPos) {
        let src = self.views.get(&win).and_then(|v| self.open(win)?.doc.sheet(&v.sheet)?.cell(p.row, p.col)?.src.clone());
        if let Some(s) = src {
            self.acts.push(Act::Jump(s));
        }
    }

    // ---- opening, closing, saving ----

    /// A flow from a file, a preset or someone's share replaces this one.
    fn adopt(&mut self, win: u64, next: Open, st: &FlowSettings) {
        self.leave_sharing();
        let autosave = !next.foreign && st.autosave;
        self.flow = Some(Open { autosave, ..next });
        self.autosave_at = None;
        self.store_at = Some(0.0);
        for v in self.views.values_mut() {
            v.edit = None;
            v.sheet.clear();
            v.find.open = false;
        }
        self.show(win);
    }

    /// Open the dock in this window, with the keyboard.
    fn show(&mut self, win: u64) {
        let v = self.view(win);
        if !v.shown() {
            v.mode = Mode::Open;
        }
        v.focused = true;
        v.take_focus = true;
        self.settle_view(win);
    }

    fn close(&mut self) {
        self.leave_sharing();
        self.flow = None;
        self.speech = false;
        self.autosave_at = None;
        self.store_at = Some(0.0);
        let making = self.preset.as_ref().map(|(p, _)| p.win);
        for (w, v) in &mut self.views {
            if Some(*w) != making {
                *v = View { height: v.height, show_tabs: v.show_tabs, zoom: v.zoom, ..View::default() };
            }
        }
    }

    fn preset_busy(&mut self) -> bool {
        let busy = self.preset.is_some();
        if busy {
            self.say("Save or cancel the preset first.");
        }
        busy
    }

    fn note_recent(&mut self) {
        let Some((path, name)) = self.flow.as_ref().and_then(|f| Some((f.path.clone()?, f.name.clone()?))) else { return };
        self.recents.retain(|r| r.path != path);
        self.recents.insert(0, RecentFlow { path, name, at: now_ms() });
        self.recents.truncate(12);
        self.store_at = Some(0.0);
    }

    fn write(&mut self, path: &Path, st: &FlowSettings) -> std::io::Result<()> {
        let f = self.flow.as_mut().expect("a flow is open");
        crate::persist::write_atomic(path, &xlsx::flow_to_xlsx(&f.doc, &st.aff, &st.neg))?;
        f.dirty = false;
        self.autosave_at = None;
        self.store_at = Some(0.0);
        Ok(())
    }

    /// Save the flow. `quiet`: autosave. False when it isn't saved.
    fn save(&mut self, win: u64, save_as: bool, quiet: bool, st: &FlowSettings) -> bool {
        if self.editing_preset(win) {
            if !quiet {
                self.save_preset(win);
            }
            return false;
        }
        if !quiet {
            self.commit(win);
        }
        let Some(f) = &self.flow else { return false };
        let name = f.name.clone().unwrap_or_else(default_file_name);
        if let Some(p) = f.path.clone().filter(|_| !save_as) {
            if f.foreign {
                if !quiet {
                    self.ask = Some((win, Ask::Foreign));
                }
                return false;
            }
            if self.write(&p, st).is_ok() {
                if !quiet {
                    self.say(format!("Saved {name}"));
                }
                return true;
            }
            // Moved or deleted: fall through to Save As.
        }
        if quiet {
            return false;
        }
        let mut d = rfd::FileDialog::new().add_filter("Flow (Excel spreadsheet)", &["xlsx"]).set_file_name(&name);
        if let Some(dir) = self.flow.as_ref().and_then(|f| f.path.as_ref()).and_then(|p| p.parent()) {
            d = d.set_directory(dir);
        }
        let Some(path) = d.save_file() else { return false };
        let path = if path.extension().is_some() { path } else { path.with_extension("xlsx") };
        if let Err(e) = self.write(&path, st) {
            self.say(format!("Couldn’t save the flow: {e}"));
            return false;
        }
        let name = path.file_name().map_or(name, |n| n.to_string_lossy().into_owned());
        if let Some(f) = &mut self.flow {
            (f.name, f.path, f.foreign) = (Some(name.clone()), Some(path), false);
        }
        self.note_recent();
        self.say(format!("Saved {name}"));
        true
    }

    fn rename(&mut self, win: u64, typed: &str) {
        let name = strip_xlsx(typed.trim()).to_string();
        let preset = self.editing_preset(win);
        let Some(o) = self.open_mut(win) else { return };
        if name.is_empty() || (o.name.is_none() && name == UNNAMED) || name == o.title() {
            return;
        }
        if preset {
            o.name = Some(name);
            return;
        }
        let full = format!("{name}.xlsx");
        if let Some(from) = o.path.clone() {
            let to = from.with_file_name(&full);
            // A change of case only is the same file on a Mac.
            let same = to.to_string_lossy().to_lowercase() == from.to_string_lossy().to_lowercase();
            if to.exists() && !same {
                return self.say(format!("There's already a file named {full} there."));
            }
            if std::fs::rename(&from, &to).is_err() {
                return self.say("The flow couldn’t be renamed.");
            }
            o.path = Some(to);
        }
        // Not saved yet: the name is what Save will suggest.
        o.name = Some(full);
        self.store_at = Some(0.0);
        self.note_recent();
    }

    /// The open flow's file, when it holds everything.
    pub(super) fn saved_file(&self) -> Option<PathBuf> {
        self.flow.as_ref().filter(|f| !f.dirty).and_then(|f| f.path.clone())
    }

    /// What happens before the open flow goes away: autosave finishes
    /// quietly; other unsaved changes are asked about.
    fn settle(&mut self, win: u64, then: Then, st: &FlowSettings) {
        self.commit(win);
        if self.flow.as_ref().is_some_and(|f| f.dirty && f.autosave && f.path.is_some()) {
            self.save(win, false, true, st);
        }
        if self.flow.as_ref().is_some_and(|f| f.dirty) {
            self.ask = Some((win, Ask::Unsaved(then)));
        } else {
            self.ask = None;
            self.go_on(win, then, st);
        }
    }

    fn go_on(&mut self, win: u64, then: Then, st: &FlowSettings) {
        match then {
            Then::Close => self.close(),
            Then::Start(doc) => self.adopt(win, Open::new(*doc, None, None, true), st),
            Then::Pick => {
                if let Some(p) = rfd::FileDialog::new().add_filter("Flow (Excel spreadsheet)", &["xlsx"]).pick_file() {
                    self.read(win, &p, st);
                }
            }
            Then::Path(p) => self.read(win, &p, st),
            Then::Join(code) => self.acts.push(Act::Join(code)),
        }
    }

    fn read(&mut self, win: u64, path: &Path, st: &FlowSettings) {
        let Ok(bytes) = std::fs::read(path) else {
            return self.say("That flow couldn’t be opened. It may have moved.");
        };
        match xlsx::xlsx_to_flow(&bytes) {
            Ok(doc) => {
                let name = path.file_name().map(|n| n.to_string_lossy().into_owned());
                let foreign = !xlsx::is_cardmirror_xlsx(&bytes);
                self.adopt(win, Open { foreign, ..Open::new(doc, name, Some(path.to_path_buf()), true) }, st);
                self.note_recent();
            }
            Err(m) => self.say(m),
        }
    }

    // ---- presets ----

    fn enter_preset(&mut self, win: u64, from: Option<Preset>, st: &FlowSettings) {
        if self.preset_busy() || (from.is_none() && self.presets.len() >= MAX_PRESETS) {
            return;
        }
        self.commit(win);
        let back = self.view(win).mode;
        let (id, name, doc) = from.map_or_else(|| (fd::new_id(), None, st.blank()), |p| (p.id, Some(p.name), p.doc));
        let edit = PresetEdit { win, id, start: doc.sheets.clone(), back };
        self.preset = Some((edit, Open::new(doc, name, None, false)));
        self.view(win).sheet.clear();
        self.show(win);
    }

    fn exit_preset(&mut self) {
        let Some((p, _)) = self.preset.take() else { return };
        let v = self.view(p.win);
        v.edit = None;
        v.sheet.clear();
        v.mode = p.back;
        if !v.shown() {
            v.focused = false;
        }
        self.settle_view(p.win);
    }

    fn save_preset(&mut self, win: u64) {
        self.commit(win);
        let Some((p, o)) = &self.preset else { return };
        let Some(name) = o.name.clone() else {
            let n = self.presets.len() + 1;
            self.ask = Some((win, Ask::NamePreset(format!("Preset {n}"))));
            self.ask_fresh = true;
            return;
        };
        let made = Preset { id: p.id.clone(), name: name.clone(), doc: o.doc.clone() };
        match self.presets.iter().position(|x| x.id == made.id) {
            Some(i) => self.presets[i] = made,
            None if self.presets.len() < MAX_PRESETS => self.presets.push(made),
            None => return self.say("The preset couldn’t be saved."),
        }
        self.store();
        self.exit_preset();
        self.say(format!("Saved the preset “{name}”"));
    }

    fn cancel_preset(&mut self, win: u64) {
        self.commit(win);
        if self.preset.as_ref().is_some_and(|(p, o)| p.start != o.doc.sheets) {
            self.ask = Some((win, Ask::DiscardPreset));
        } else {
            self.exit_preset();
        }
    }

    // ---- co-flowing ----

    fn leave_sharing(&mut self) {
        self.session = None;
        if self.coflow.take().is_some() {
            self.store_at = Some(0.0);
        }
    }

    /// What the relay session did since the last frame.
    fn poll_session(&mut self, now: f64, win: u64, st: &FlowSettings) {
        let Some(mut s) = self.session.take() else { return };
        let events = s.poll(self.flow.as_ref().map(|f| &f.doc));
        self.session = Some(s);
        for e in events {
            match e {
                Event::Hosted => {
                    let Some(s) = &self.session else { return };
                    self.coflow = Some((s.code.clone(), true));
                    self.store_at = Some(0.0);
                    self.acts.push(Act::Copy(s.code.clone()));
                    self.say("Sharing. The code is copied: send it to the people flowing with you.");
                }
                Event::Joined(doc) => {
                    if std::mem::take(&mut self.joining) {
                        let session = self.session.take();
                        self.adopt(win, Open::new(doc, None, None, true), st);
                        self.session = session;
                    } else if let Some(f) = &mut self.flow {
                        let was = f.doc.pf_first();
                        f.doc = doc;
                        self.follow_order(was, None);
                    }
                    if let Some(s) = &self.session {
                        let host = self.coflow.as_ref().is_some_and(|c| c.1);
                        self.coflow = Some((s.code.clone(), host));
                    }
                    self.store_at = Some(0.0);
                }
                Event::Failed(m) => {
                    let ended = m.contains("ended") || m.contains("nothing in it");
                    self.session = None;
                    if std::mem::take(&mut self.joining) {
                        self.say(if ended { "That shared flow has ended." } else { "The shared flow couldn’t be reached." });
                    } else if self.coflow.is_some() && !ended {
                        self.rejoin_at = now + 5.0;
                    } else if self.coflow.is_some() {
                        self.leave_sharing();
                        self.say("The shared flow was ended. Your copy stays here.");
                    } else {
                        self.say(format!("The flow couldn’t be shared: {m}"));
                    }
                    return;
                }
                Event::Remote(won) => {
                    let Some(f) = &mut self.flow else { continue };
                    let was = f.doc.pf_first();
                    ops::apply_ops(&mut f.doc, &won);
                    // A flow with a file keeps that file current.
                    if f.path.is_some() {
                        f.dirty = true;
                        self.autosave_at = Some(0.0);
                    }
                    self.store_at.get_or_insert(0.0);
                    self.follow_order(was, None);
                }
                Event::Status(Status::Ended) => {
                    self.leave_sharing();
                    self.say("The shared flow was ended. Your copy stays here.");
                    return;
                }
                Event::Status(Status::Full) => {
                    self.leave_sharing();
                    self.say("That shared flow is full (10 people at most).");
                    return;
                }
                Event::Status(_) => {}
                Event::CloseFailed => self.say("The relay couldn’t be reached, so the shared flow is still open for others."),
            }
        }
    }
}

// ---------------------------------------------------------------------------
// Keys

/// What a key does in the grid.
enum GridKey {
    Undo(bool),
    Save(bool),
    OpenFlow,
    Mark(Mark),
    Draw,
    Find,
    Jump,
    All,
    Tab(bool),
    InsertRows,
    InsertCell,
    DeleteRows,
    DeleteCells,
    MoveCells(bool),
    Indent(i8),
    Arrow(isize, isize, bool),
    TabKey(bool),
    Home(bool),
    End(bool),
    Page(isize, bool),
    Edit,
    Erase(bool),
    Escape,
}

/// `onGridKey`, for the keys that are the flow's own.
fn grid_key(key: Key, m: Modifiers) -> Option<GridKey> {
    use GridKey as G;
    let mod_ = m.command || m.ctrl;
    if mod_ && m.alt {
        return match key {
            Key::OpenBracket => Some(G::Indent(-1)),
            Key::CloseBracket => Some(G::Indent(1)),
            _ => None,
        };
    }
    if mod_ {
        return Some(match (key, m.shift) {
            (Key::Z, s) => G::Undo(s),
            (Key::Y, _) => G::Undo(true),
            (Key::S, s) => G::Save(s),
            (Key::O, true) => G::OpenFlow,
            (Key::B, _) => G::Mark(Mark::Bold),
            (Key::I, _) => G::Mark(Mark::Italic),
            (Key::U, s) => G::Mark(if s { Mark::Dunder } else { Mark::Underline }),
            (Key::X, true) => G::Mark(Mark::Strike),
            (Key::L, _) => G::Draw,
            (Key::F, false) => G::Find,
            (Key::J, _) => G::Jump,
            (Key::A, _) => G::All,
            (Key::OpenBracket, _) => G::Tab(true),
            (Key::CloseBracket, _) => G::Tab(false),
            (Key::Enter, s) => if s { G::InsertRows } else { G::InsertCell },
            (Key::Backspace | Key::Delete, s) => if s { G::DeleteRows } else { G::DeleteCells },
            (Key::ArrowUp, false) => G::MoveCells(false),
            (Key::ArrowDown, false) => G::MoveCells(true),
            _ => return None,
        });
    }
    if m.alt {
        return None;
    }
    let s = m.shift;
    Some(match key {
        Key::ArrowUp => G::Arrow(-1, 0, s),
        Key::ArrowDown => G::Arrow(1, 0, s),
        Key::ArrowLeft => G::Arrow(0, -1, s),
        Key::ArrowRight => G::Arrow(0, 1, s),
        Key::Tab => G::TabKey(s),
        Key::Home => G::Home(s),
        Key::End => G::End(s),
        Key::PageDown => G::Page(1, s),
        Key::PageUp => G::Page(-1, s),
        Key::Enter | Key::F2 => G::Edit,
        Key::Backspace => G::Erase(true),
        Key::Delete => G::Erase(false),
        Key::Escape => G::Escape,
        _ => return None,
    })
}

/// Commands a key still reaches while the flow has the keyboard: they act on
/// the app, not on a document (`PASS_THROUGH`).
const PASS_THROUGH: &[&str] = &[
    "newDocument", "openFile", "openQuickCardSearch", "openShortcutsReference", "zoomIn", "zoomOut", "zoomReset", "toggleNavPane", "goHome", "newSpeechDocument", "resetDefaultColors", "closeDocOrWindow", "switchWindow",
    "cycleDocNext", "cycleDocPrev", "toggleSlotExpand", "hideSlot", "revealAllSlots", "manageQuickCards", "collabStartSession", "joinSharedFlow", "collabJoinSession", "collabCopyShareCode", "collabCopyInviteLink", "collabInviteStarred",
    "collabEndSession", "sharedTimerLeave", "showPerformanceStats", "timerStartPause", "timerStartAffPrep", "timerStartNegPrep", "timerReset", "timerToggleVisible", "cycleTimerPreset", "openSettings",
];

fn grid_id(win: u64) -> egui::Id {
    egui::Id::new(("flow-grid", win))
}
fn edit_id(win: u64) -> egui::Id {
    egui::Id::new(("flow-cell-edit", win))
}
fn find_id(win: u64) -> egui::Id {
    egui::Id::new(("flow-find", win))
}

impl App {
    /// The flow's keys, before anything else sees them. True while the flow
    /// has the keyboard, so nothing else acts on the document behind it.
    pub(super) fn flow_keys(&mut self, ctx: &egui::Context) -> bool {
        let win = self.win_id;
        if !self.flows.focused(win) || self.flows.ask.is_some() {
            return false;
        }
        let Some(f) = ctx.memory(|m| m.focused()) else { return false };
        if f == find_id(win) {
            return true;
        }
        if f == edit_id(win) {
            self.flow_edit_keys(ctx);
            return true;
        }
        if f != grid_id(win) {
            return false;
        }
        let events: Vec<egui::Event> = ctx.input_mut(|i| {
            let (mine, rest) = std::mem::take(&mut i.events).into_iter().partition(|e| {
                matches!(e, egui::Event::Key { pressed: true, key, modifiers, .. } if grid_key(*key, *modifiers).is_some()) || matches!(e, egui::Event::Copy | egui::Event::Cut | egui::Event::Paste(_) | egui::Event::Text(_))
            });
            i.events = rest;
            mine
        });
        for e in events {
            // A key that started an edit leaves the rest of the typing to it.
            if let Some(ed) = self.flows.view(win).edit.as_mut() {
                if let egui::Event::Text(t) = &e {
                    ed.text.push_str(t);
                    continue;
                }
                self.flows.commit(win);
            }
            let r = self.flows.view(win).range();
            match e {
                egui::Event::Key { key, modifiers, .. } => {
                    if let Some(k) = grid_key(key, modifiers) {
                        self.flow_grid_key(k);
                    }
                }
                egui::Event::Text(t) => self.flows.begin_edit(win, Some(&t)),
                egui::Event::Copy | egui::Event::Cut => {
                    let sheet = self.flows.view(win).sheet.clone();
                    // egui reports ⌘⇧X as a cut; here it is Strikethrough.
                    if matches!(e, egui::Event::Cut) && ctx.input(|i| i.modifiers.shift) {
                        self.flows.run_mark(win, Some(Mark::Strike));
                        continue;
                    }
                    if let Some(t) = self.flows.open(win).and_then(|o| o.doc.sheet(&sheet)).map(|s| s.to_tsv(r)) {
                        ctx.copy_text(t);
                    }
                    if matches!(e, egui::Event::Cut) {
                        self.flows.change(win, |s| s.clear_range(r));
                    }
                }
                egui::Event::Paste(t) if !t.is_empty() => {
                    let mut got = r;
                    let cols = self.flows.cols(win);
                    self.flows.change(win, |s| got = s.paste_tsv(CellPos::new(r.r1, r.c1), &t, cols));
                    let v = self.flows.view(win);
                    (v.anchor, v.head) = (CellPos::new(got.r1, got.c1), CellPos::new(got.r2, got.c2));
                    self.flows.settle_view(win);
                }
                _ => {}
            }
        }
        // Ribbon keys: the style keys style cells, app-level ones pass
        // through, and the rest would act on the document behind: swallow.
        let mut map = crate::keymap::bindings(&self.settings.key_overrides, &self.settings.keyboard_macros);
        map.retain(|c, _| c.cmd || c.ctrl || c.alt || (Key::F1..=Key::F12).contains(&c.key));
        while let Some(a) = crate::keymap::take(ctx, &map) {
            let crate::keymap::Action::Command(id) = a else { continue };
            let r = self.flows.view(win).range();
            match id {
                "setHat" | "setBlock" => {
                    self.flows.commit(win);
                    self.flows.change(win, |s| s.toggle_heading(r, id == "setHat"));
                }
                "setPocket" | "setTag" | "applyEmphasis" | "toggleBold" => self.flows.run_mark(win, Some(Mark::Bold)),
                "applyUnderline" => self.flows.run_mark(win, Some(Mark::Underline)),
                "toggleItalic" => self.flows.run_mark(win, Some(Mark::Italic)),
                "clearToNormal" => self.flows.run_mark(win, None),
                "markActiveAsSpeech" => {
                    let on = !self.flows.speech;
                    self.flows.set_speech(win, on);
                }
                "saveAs" => {
                    let st = self.settings.flow.clone();
                    self.flows.save(win, true, false, &st);
                }
                id if PASS_THROUGH.contains(&id) => self.exec(id, ctx),
                _ => {}
            }
        }
        true
    }

    fn flow_grid_key(&mut self, k: GridKey) {
        let win = self.win_id;
        let st = self.settings.flow.clone();
        let row_h = (st.row_height as f32 * self.flows.view(win).zoom as f32 / 100.0).max(1.0);
        let f = &mut self.flows;
        let (r, head, anchor) = {
            let v = f.view(win);
            (v.range(), v.head, v.anchor)
        };
        let (row, col) = (head.row as isize, head.col as isize);
        let sheet = f.views.get(&win).and_then(|v| f.open(win)?.doc.sheet(&v.sheet));
        let here = sheet.and_then(|s| s.cell(head.row, head.col)).cloned().unwrap_or_default();
        let under = sheet.is_some_and(|s| s.under_hat(head.row, head.col));
        let rows = sheet.map_or(1, |s| s.rows);
        match k {
            GridKey::Undo(redo) => f.undo(win, redo),
            GridKey::Save(save_as) => {
                f.save(win, save_as, false, &st);
            }
            GridKey::OpenFlow => self.open_flow(),
            GridKey::Mark(m) => f.run_mark(win, Some(m)),
            GridKey::Draw => f.toggle_drawing(win),
            GridKey::Find => {
                let v = f.view(win);
                (v.find.open, v.find.focus) = (true, true);
            }
            GridKey::Jump => f.jump_from(win, head),
            GridKey::All => {
                let cols = f.cols(win);
                let v = f.view(win);
                (v.anchor, v.head) = (CellPos::new(0, 0), CellPos::new(rows - 1, cols - 1));
            }
            GridKey::Tab(back) => f.step_tab(win, back),
            GridKey::InsertRows => f.change(win, |s| s.insert_rows(r.r1, r.r2 - r.r1 + 1)),
            GridKey::InsertCell => f.insert_cell(win),
            GridKey::DeleteRows => f.change(win, |s| s.delete_rows(r.r1, r.r2)),
            GridKey::DeleteCells => f.change(win, |s| s.delete_cells(r)),
            GridKey::MoveCells(down) => f.move_selection(win, down),
            GridKey::Indent(d) => f.change(win, |s| s.shift_indent(r, d)),
            GridKey::Arrow(dr, dc, s) => f.move_to(win, row + dr, col + dc, s),
            GridKey::TabKey(back) => {
                if !back && !here.text.is_empty() && here.indent == 0 && !here.dunder && under {
                    f.change(win, |s| s.cells.get_mut(&(head.row, head.col)).expect("it has text").indent = 1);
                } else {
                    f.move_to(win, row, col + if back { -1 } else { 1 }, false);
                }
            }
            GridKey::Home(s) => f.move_to(win, row, 0, s),
            GridKey::End(s) => f.move_to(win, row, isize::MAX, s),
            GridKey::Page(dir, s) => {
                let n = ((f.view(win).height - 54.0) / row_h).floor().max(2.0) as isize - 1;
                f.move_to(win, row + dir * n, col, s);
            }
            GridKey::Edit => f.begin_edit(win, None),
            GridKey::Erase(back) => {
                // On one indented cell, Backspace takes the indent off first.
                if back && anchor == head && here.indent > 0 && !here.text.is_empty() {
                    f.change(win, |s| s.shift_indent(r, -1));
                } else {
                    f.change(win, |s| s.clear_range(r));
                }
            }
            GridKey::Escape => {
                let v = f.view(win);
                if v.drawing {
                    (v.drawing, v.draw_from) = (false, None);
                } else {
                    v.anchor = v.head;
                }
            }
        }
    }

    /// Keys while a cell is being typed in (`onEditorKey`).
    fn flow_edit_keys(&mut self, ctx: &egui::Context) {
        let win = self.win_id;
        let st = self.settings.flow.clone();
        let at_start = egui::TextEdit::load_state(ctx, edit_id(win)).and_then(|s| s.cursor.char_range()).is_some_and(|r| r.primary.index == 0 && r.secondary.index == 0);
        let keys: Vec<(Key, Modifiers)> = ctx.input(|i| i.events.iter().filter_map(|e| if let egui::Event::Key { key, pressed: true, modifiers, .. } = e { Some((*key, *modifiers)) } else { None }).collect());
        for (key, m) in keys {
            let f = &mut self.flows;
            let Some(e) = f.views.get_mut(&win).and_then(|v| v.edit.as_mut()) else { return };
            let (row, col, typed, indent) = (e.row as isize, e.col as isize, e.typed, e.indent);
            let mod_ = m.command || m.ctrl;
            let eat = |ctx: &egui::Context| {
                ctx.input_mut(|i| i.events.retain(|x| !matches!(x, egui::Event::Key { key: k, pressed: true, .. } if *k == key) && !(key == Key::Tab && matches!(x, egui::Event::Text(t) if t == "\t"))))
            };
            let leave = |f: &mut FlowDock, to: Option<(isize, isize)>| {
                f.commit(win);
                if let Some((r, c)) = to {
                    f.move_to(win, r, c, false);
                }
                f.view(win).take_focus = true;
            };
            match key {
                Key::Escape => {
                    eat(ctx);
                    let v = f.view(win);
                    (v.edit, v.take_focus) = (None, true);
                }
                Key::Enter if !m.shift && !m.alt && !mod_ => {
                    eat(ctx);
                    leave(f, Some((row + 1, col)));
                }
                // Backspace at the start takes the indent off; Tab puts it back.
                Key::Backspace if at_start && indent > 0 && !mod_ => {
                    eat(ctx);
                    e.indent -= 1;
                }
                Key::Tab => {
                    eat(ctx);
                    let under = {
                        let sheet = f.view(win).sheet.clone();
                        f.open(win).and_then(|o| o.doc.sheet(&sheet)).is_some_and(|s| s.under_hat(row as usize, col as usize))
                    };
                    if !m.shift && at_start && indent == 0 && under {
                        f.view(win).edit.as_mut().expect("still editing").indent = 1;
                    } else {
                        leave(f, Some((row, col + if m.shift { -1 } else { 1 })));
                    }
                }
                Key::ArrowUp | Key::ArrowDown if typed && !m.shift && !mod_ => {
                    eat(ctx);
                    leave(f, Some((row + if key == Key::ArrowUp { -1 } else { 1 }, col)));
                }
                Key::F if mod_ && !m.shift => {
                    eat(ctx);
                    leave(f, None);
                    let v = f.view(win);
                    (v.find.open, v.find.focus) = (true, true);
                }
                Key::S if mod_ => {
                    eat(ctx);
                    leave(f, None);
                    f.save(win, m.shift, false, &st);
                }
                _ => {}
            }
        }
    }

    // ---- what the rest of the app calls ----

    /// Start a new flow: the pop-up with a blank one and the presets.
    pub(super) fn new_flow(&mut self) {
        if !self.flows.preset_busy() {
            self.home_open = false;
            self.flows.ask = Some((self.win_id, Ask::NewFlow));
        }
    }

    /// `joinSharedFlow`: join someone's shared flow by its code, the one
    /// given (a join box) or one asked for (Search Everything).
    pub(super) fn join_shared_flow(&mut self, code: Option<&str>) {
        if self.flows.preset_busy() {
            return;
        }
        if !self.settings.pairing_enabled {
            return self.flows.say("Turn on Enable collaboration in Settings → Collaboration first.");
        }
        let (win, st) = (self.win_id, self.settings.flow.clone());
        match code.map(str::trim) {
            None => {
                self.flows.ask = Some((win, Ask::JoinCode(String::new())));
                self.flows.ask_fresh = true;
            }
            Some(c) if ops::decode_code(c).is_some() => {
                self.home_open = false;
                self.flows.settle(win, Then::Join(c.to_string()), &st);
            }
            Some(_) => self.flows.say("That isn’t a flow share code."),
        }
    }

    /// Pick an .xlsx and open it as the flow.
    pub(super) fn open_flow(&mut self) {
        if !self.flows.preset_busy() {
            self.home_open = false;
            let (win, st) = (self.win_id, self.settings.flow.clone());
            self.flows.settle(win, Then::Pick, &st);
        }
    }

    /// Open the flow at `path` (Search Everything, the home screen).
    pub(super) fn open_flow_path(&mut self, path: &Path) {
        if self.flows.preset_busy() {
            return;
        }
        self.home_open = false;
        let (win, st) = (self.win_id, self.settings.flow.clone());
        if self.flows.flow.as_ref().is_some_and(|f| f.path.as_deref() == Some(path)) {
            self.flows.show(win);
        } else {
            self.flows.settle(win, Then::Path(path.to_path_buf()), &st);
        }
    }

    /// Autosave, storage, the relay session and the dock's messages.
    pub(super) fn flow_tick(&mut self, ctx: &egui::Context) {
        let now = ctx.input(|i| i.time);
        let st = self.settings.flow.clone();
        let win = if self.flows.views.contains_key(&self.dialog_win) { self.dialog_win } else { self.win_id };
        self.flows.poll_session(now, win, &st);
        // After a relaunch: back into the shared flow, when the relay answers.
        if self.flows.session.is_none() && self.flows.preset.is_none() && now >= self.flows.rejoin_at && self.settings.pairing_enabled {
            if let Some((code, _)) = self.flows.coflow.clone() {
                let relay = self.relay(None);
                self.flows.session = Session::join(relay, &code, ctx);
            }
        }
        // Timers count from the last change (0 = it just happened).
        for (at, wait) in [(&mut self.flows.autosave_at, 2.0), (&mut self.flows.store_at, 0.5)] {
            if *at == Some(0.0) {
                *at = Some(now + wait);
            }
            if let Some(t) = *at {
                ctx.request_repaint_after(std::time::Duration::from_secs_f64((t - now).max(0.0)));
            }
        }
        if self.flows.autosave_at.is_some_and(|t| now >= t) {
            self.flows.autosave_at = None;
            if self.flows.flow.as_ref().is_some_and(|f| f.dirty && f.autosave && f.path.is_some()) {
                self.flows.save(win, false, true, &st);
            }
        }
        if self.flows.store_at.is_some_and(|t| now >= t) {
            self.flows.store();
        }
        for a in std::mem::take(&mut self.flows.acts) {
            match a {
                Act::Say(m) => self.say(m, ctx),
                Act::Join(code) => {
                    let relay = self.relay(None);
                    self.flows.joining = true;
                    self.flows.session = Session::join(relay, &code, ctx);
                }
                Act::Copy(t) => ctx.copy_text(t),
                Act::TakeSpeech => self.speech = None,
                Act::Jump(token) => self.flow_jump(&token, ctx),
            }
        }
        // A document marked as speech doc takes the role from the flow.
        self.flows.speech &= self.speech.is_none();
    }

    /// Go to the card a sent row came from.
    fn flow_jump(&mut self, token: &str, ctx: &egui::Context) {
        use cardmirror_core::plugin_extract as px;
        let Some(src) = px::parse_token(token) else { return };
        let found = |t: &super::Tab| t.editor.doc.doc_id.as_deref() == Some(src.doc_id.as_str());
        let Some(uid) = self.all_tabs().find(|t| found(t)).map(|t| t.uid) else {
            let what = if src.doc_title.is_empty() { "the document it came from" } else { &src.doc_title };
            return self.say(format!("Open {what} to jump to this card."), ctx);
        };
        if let Some(w) = self.others.iter().find(|w| w.tabs.iter().any(|t| t.uid == uid)).map(|w| w.id) {
            self.focus_window(w, ctx);
            if let Some(w) = self.others.iter_mut().find(|x| x.id == w) {
                w.active = w.tabs.iter().position(|t| t.uid == uid).unwrap_or(w.active);
                w.refocus_editor = true;
            }
        } else {
            self.focus_uid(uid);
            let win = self.win_id;
            self.flows.unfocus(win);
            let v = self.flows.view(win);
            if v.mode == Mode::Max {
                v.mode = Mode::Open;
            }
            self.refocus_editor = true;
        }
        let Some(t) = self.tab_by_uid_mut(uid) else { return };
        match px::resolve_source(&t.editor.doc, &src) {
            Some(p) => {
                t.editor.sel = cardmirror_core::Selection::caret(cardmirror_core::Pos::new(p, 0));
                t.editor.scroll_to_cursor = true;
            }
            None => self.say("That card isn’t in the document anymore.", ctx),
        }
    }

    /// The flow is the speech doc: put the card at the cursor in it. False
    /// when it isn't, and the send goes to the speech document.
    pub(super) fn flow_takes_send(&mut self, at_end: bool, ctx: &egui::Context) -> bool {
        if !self.flows.speech || self.flows.flow.is_none() {
            return false;
        }
        let win = self.win_id;
        if self.flows.focused(win) {
            self.say("Put the cursor in a document to send its card to the flow.", ctx);
            return true;
        }
        let t = &mut self.tabs[self.active];
        if t.editor.doc.doc_id.is_none() {
            // The rows link back to their card by the document's id.
            let id = cardmirror_core::new_heading_id();
            t.editor.doc.doc_id = Some(id.clone());
            if let Some(p) = t.path.clone() {
                self.stamp_doc_id(&p, &id);
            }
        }
        let t = &self.tabs[self.active];
        let sel = t.editor.sel;
        let items = match cardmirror_core::plugin_extract::extract(&t.editor.doc, sel.anchor, sel.head, t.editor.doc.doc_id.as_deref().unwrap_or(""), &t.title) {
            Ok(i) => i,
            Err(_) => {
                self.say("Nothing to send: put the cursor in a card or heading, or select some text.", ctx);
                return true;
            }
        };
        let runs = receive::plan_send(&items, self.settings.flow.section_titles);
        if runs.is_empty() {
            self.say("Nothing to send there.", ctx);
            return true;
        }
        self.flows.commit(win);
        self.flows.settle_view(win);
        let head = self.flows.view(win).head;
        let (mut total, mut last, mut to) = (0, head, String::new());
        self.flows.change_doc(win, |d| {
            let open = d.active_sheet.clone();
            for run in runs {
                let i = match run.pocket.as_deref().map(str::trim) {
                    Some(name) => match d.sheets.iter().position(|s| s.name.trim().to_lowercase() == name.to_lowercase()) {
                        Some(i) => i,
                        None => {
                            d.sheets.push(Sheet::new(d.unique_name(name, None), None));
                            d.sheets.len() - 1
                        }
                    },
                    None => d.active_index(),
                };
                let s = &mut d.sheets[i];
                d.active_sheet = s.id.clone();
                to = s.name.clone();
                let n = run.rows.len();
                if n == 0 {
                    continue;
                }
                let from = if at_end || s.id != open { s.last_used_row(head.col).map_or(0, |r| r + 2) } else { head.row };
                let start = s.find_free_run(head.col, from, n);
                for (k, cell) in run.rows.into_iter().enumerate() {
                    if let Some(c) = cell.filter(|_| start + k < MAX_ROWS) {
                        s.set_cell(start + k, head.col, Some(c));
                        total += 1;
                    }
                }
                if start + n + 2 > s.rows {
                    s.rows = (start + n + 20).min(MAX_ROWS);
                }
                last = CellPos::new(start + n, head.col);
            }
        });
        let v = self.flows.view(win);
        v.select(last);
        v.reveal = true;
        let small = if v.shown() { "" } else { " (the flow is minimized)" };
        self.flows.settle_view(win);
        self.say(if total == 0 { format!("Opened {to} in the flow.") } else { format!("Sent {total} row{} to {to}{small}.", if total == 1 { "" } else { "s" }) }, ctx);
        true
    }
}
