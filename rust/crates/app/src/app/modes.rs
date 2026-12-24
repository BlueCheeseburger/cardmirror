//! Selecting without dragging: hover select (`hover-select-ui.ts`) and the
//! parts it shares with hat mode (`hatmode.rs`): the precision and chunk
//! keys, what is drawn over the text, and the session's tally.
//!
//! Keys are read before the documents draw (`modes_input`); the pointer is
//! followed, and everything drawn, right after (`modes_frame`), so what is
//! drawn always fits the text under it.

use cardmirror_core::pick::{self, Anchor, Phrases, Span, Step, Wheel, WheelReader};
use cardmirror_core::{Para, Pos, Selection};
use eframe::egui::{self, pos2, vec2, Color32, Event, Id, Key, Modifiers, Pos2, Rect, Stroke, StrokeKind};
use serde::{Deserialize, Serialize};

use super::hatmode::Hat;
use super::modebar::{Bar, Cap, CapState, Ink, Model, Pressed};
use super::App;
use crate::chrome::{self, Tokens};
use crate::editor::pick::{Hit, Hold};
use crate::editor::Editor;
use crate::keymap::Combo;

/// Settings → Accessibility → Selecting without dragging.
#[derive(Serialize, Deserialize, Clone, Debug, PartialEq)]
#[serde(default)]
pub struct ModePrefs {
    /// `hoverSelectPreset`: "homerow", "frow" or "custom".
    pub preset: String,
    /// `hoverSelectFRowStart`: 2 to 9.
    pub frow_start: u8,
    /// `hoverSelectHomeRowStart`.
    pub home_start: String,
    /// `hoverSelectCustomKeys`: precision, underline, emphasis, highlight.
    pub custom: [String; 4],
    /// `hoverSelectArmOnOpen`.
    pub arm_on_open: bool,
    /// `hoverSelectKeyDisplay`.
    pub key_display: bool,
    /// `hoverSelectWheel`: "auto", "on" or "off".
    pub wheel: String,
    /// `hoverSelectWheelStep`.
    pub wheel_step: f32,
    /// `hoverSelectStackSeconds`.
    pub stack_seconds: f32,
    /// `hoverSelectChunkKey`.
    pub chunk_key: String,
    /// `hoverSelectNudge`.
    pub nudge: bool,
    /// `hoverSelectStickyEnds`.
    pub sticky_ends: bool,
    /// `hoverSelectGrip`: "off", "light" or "firm".
    pub grip: String,
    /// `hoverSelectDwell`, `hoverSelectDwellSeconds`.
    pub dwell: bool,
    pub dwell_seconds: f32,
    /// `dragPrecisionKey`.
    pub drag_key: String,
    /// `precisionKeyLatches`.
    pub latches: bool,
    /// `hatModeOrder`: "homerow" or "alphabetical".
    pub hat_order: String,
    /// `hatModeAutoAdvance`.
    pub hat_advance: bool,
    /// `hatModeSentenceTrim`.
    pub hat_trim: bool,
    /// `hatModeWheel`: "window" or "scroll".
    pub hat_wheel: String,
    /// `dragFreeTally`.
    pub tally: bool,
}

impl Default for ModePrefs {
    fn default() -> Self {
        ModePrefs {
            preset: "homerow".into(),
            frow_start: 8,
            home_start: "a".into(),
            custom: ["F8", "F9", "F10", "F11"].map(String::from),
            arm_on_open: false,
            key_display: true,
            wheel: "auto".into(),
            wheel_step: 100.0,
            stack_seconds: 1.5,
            chunk_key: "Space".into(),
            nudge: true,
            sticky_ends: true,
            grip: "off".into(),
            dwell: false,
            dwell_seconds: 0.7,
            drag_key: String::new(),
            latches: false,
            hat_order: "homerow".into(),
            hat_advance: true,
            hat_trim: true,
            hat_wheel: "window".into(),
            tally: false,
        }
    }
}

/// The home row's keys, and the ones four keys can start on.
pub const HOME_ROW: [(&str, Key); 10] = [("A", Key::A), ("S", Key::S), ("D", Key::D), ("F", Key::F), ("G", Key::G), ("H", Key::H), ("J", Key::J), ("K", Key::K), ("L", Key::L), (";", Key::Semicolon)];

/// What a key press is compared with.
#[derive(Clone, Copy, PartialEq, Debug)]
pub enum By {
    /// Pressed alone: the key it makes, or (home row) the key's place.
    Key(Key),
    Place(Key),
    Chord(Combo),
    None,
}

#[derive(Clone, PartialEq, Debug)]
pub struct Slot {
    pub by: By,
    pub label: String,
    /// It types a character when pressed alone.
    pub printing: bool,
}

impl Slot {
    pub fn chord(spec: &str) -> Slot {
        let Some(c) = crate::keymap::parse(spec) else { return Slot { by: By::None, label: "\u{2014}".into(), printing: false } };
        let bare = !(c.cmd || c.ctrl || c.alt);
        Slot { by: By::Chord(c), label: crate::keymap::display(spec), printing: bare && prints(c.key) }
    }

    fn is(&self, p: &Press) -> bool {
        let m = p.mods;
        let bare = !(m.command || m.ctrl || m.alt || m.mac_cmd || m.shift);
        match self.by {
            By::Key(k) => bare && p.key == k,
            By::Place(k) => bare && p.place == k,
            By::Chord(c) => crate::keymap::combo_of(p.key, m) == c,
            By::None => false,
        }
    }

    /// The key coming up lets go of it.
    fn released(&self, p: &Press) -> bool {
        match self.by {
            By::Key(k) => p.key == k,
            By::Place(k) => p.place == k,
            By::Chord(c) => p.key == c.key,
            By::None => false,
        }
    }

    /// One of its modifiers is no longer down.
    fn let_go(&self, m: Modifiers) -> bool {
        matches!(self.by, By::Chord(c) if (c.cmd && !m.command) || (c.ctrl && !m.ctrl) || (c.alt && !m.alt) || (c.shift && !m.shift))
    }
}

fn prints(k: Key) -> bool {
    k == Key::Space || k.symbol_or_name().chars().count() == 1 && !matches!(k, Key::ArrowUp | Key::ArrowDown | Key::ArrowLeft | Key::ArrowRight | Key::Tab | Key::Enter | Key::Backspace | Key::Delete | Key::Escape)
}

pub fn slots(p: &ModePrefs) -> [Slot; 4] {
    match p.preset.as_str() {
        "custom" => std::array::from_fn(|i| Slot::chord(&p.custom[i])),
        "frow" => {
            let start = if (2..=9).contains(&p.frow_start) { p.frow_start } else { 8 };
            std::array::from_fn(|i| {
                let n = format!("F{}", start as usize + i);
                Slot { by: Key::from_name(&n).map_or(By::None, By::Key), label: n, printing: false }
            })
        }
        _ => {
            let i = HOME_ROW[..7].iter().position(|k| k.0.eq_ignore_ascii_case(&p.home_start)).unwrap_or(0);
            std::array::from_fn(|k| Slot { by: By::Place(HOME_ROW[i + k].1), label: HOME_ROW[i + k].0.into(), printing: true })
        }
    }
}

/// One key event.
#[derive(Clone, Copy, Debug)]
pub struct Press {
    pub key: Key,
    pub place: Key,
    pub mods: Modifiers,
    pub down: bool,
    pub repeat: bool,
}

impl Press {
    pub fn chorded(&self) -> bool {
        let m = self.mods;
        m.command || m.ctrl || m.alt || m.mac_cmd
    }

    fn types(&self) -> bool {
        !self.chorded() && (prints(self.key) || self.key == Key::Enter)
    }
}

/// A format the modes can apply.
#[derive(Clone, Copy, Debug)]
pub struct Format {
    pub id: &'static str,
    pub name: &'static str,
    pub past: &'static str,
    pub ink: Option<Ink>,
    /// The bit it leaves on a letter (`pick::Block::fmt`); 0 for Clear.
    pub bit: u8,
    /// Hat mode's own key.
    pub key: &'static str,
}

pub const FORMATS: [Format; 4] = [
    Format { id: "applyUnderline", name: "Underline", past: "Underlined", ink: Some(Ink::Underline), bit: pick::UNDERLINE, key: "K" },
    Format { id: "applyEmphasis", name: "Emphasis", past: "Emphasized", ink: Some(Ink::Emphasis), bit: pick::EMPHASIS, key: "L" },
    Format { id: "applyHighlight", name: "Highlight", past: "Highlighted", ink: Some(Ink::Highlight), bit: pick::HIGHLIGHT, key: ";" },
    Format { id: "clearToNormal", name: "Clear", past: "Cleared", ink: None, bit: 0, key: "Space" },
];

#[derive(Clone, Copy, PartialEq, Debug, Default)]
pub enum Armed {
    #[default]
    No,
    Hover,
    Hat,
}

/// A key that counts while it is down, or, latching, until it is pressed again.
#[derive(Default, Clone, Copy)]
struct Held {
    down: bool,
    latched: bool,
}

impl Held {
    fn on(&self) -> bool {
        self.down || self.latched
    }

    fn press(&mut self, latches: bool) {
        if latches { self.latched = !self.latched } else { self.down = true }
    }
}

#[derive(Default)]
enum Phase {
    #[default]
    Idle,
    /// A span is open.
    Pending { anchor: Anchor, head: Pos, before: Selection },
    /// Just formatted: another format goes on the same words.
    Stacking { anchor: Option<Anchor>, head: Pos, span: (Pos, Pos) },
}

/// What a formatted span was before, to move its end afterwards.
struct Stack {
    first: usize,
    before: Vec<Para>,
    depth: usize,
    stamp: (u64, u64),
    slots: Vec<usize>,
    dirs: Vec<(usize, i32)>,
}

#[derive(Default)]
struct Hover {
    editor: Option<Id>,
    phase: Phase,
    /// The word pointed at.
    hit: Option<(Id, Span)>,
    over_text: bool,
    slot: usize,
    wheel_hold: Option<Pos2>,
    sticky: bool,
    applied: Vec<usize>,
    stack: Option<Stack>,
    stack_until: f64,
    stack_from: Pos2,
    dwell: Option<(Pos, Pos2, f64)>,
    stamp: (u64, u64),
    texts: Vec<String>,
    reader: WheelReader,
    phrases: Option<((u64, u64), usize, Phrases)>,
}

#[derive(Default)]
struct Lens {
    /// The box it is moving to, and how far each corner was from it.
    to: Option<(Id, Span, bool)>,
    rect: Rect0,
    off: (egui::Vec2, egui::Vec2),
    at: f64,
    shown: bool,
    fade: f64,
}

/// `Rect` has no default.
#[derive(Clone, Copy)]
struct Rect0(Rect);
impl Default for Rect0 {
    fn default() -> Self {
        Rect0(Rect::NOTHING)
    }
}

/// The bars under an open span, their ends sliding to where they belong.
#[derive(Default)]
pub struct Bars {
    drawn: Vec<Rect>,
    at: f64,
}

struct Mark {
    editor: Id,
    from: Pos,
    to: Pos,
    ink: Option<Ink>,
    at: f64,
}

#[derive(Clone, Copy, Default, Debug)]
pub struct Tally {
    spans: u32,
    words: u32,
    keys: u32,
    notches: u32,
    nudges: u32,
    undone: u32,
}

/// A scroll on its way to `target`.
struct Glide {
    editor: Id,
    pos: f32,
    target: f32,
    wrote: f32,
    last: f64,
}

#[derive(Default)]
pub struct Modes {
    pub armed: Armed,
    begun: bool,
    /// The window in use.
    pub win: u64,
    pub bar: Bar,
    precise: Held,
    chunk: Held,
    /// The precision key went down for a mouse drag.
    dragging: bool,
    hover: Hover,
    pub hat: Option<Box<Hat>>,
    pub bars: Bars,
    lens: Lens,
    ink: Vec<Mark>,
    glide: Option<Glide>,
    /// The document under the pointer, last frame.
    pub over: Option<Id>,
    ptr: Pos2,
    toward: (f64, f64),
    /// The wheel is ours until then: its smoothing is dropped too.
    wheel_until: f64,
    tally: [Tally; 2],
    /// The last format: which mode, when, and how deep the history was.
    last_format: Option<(usize, f64, Id, usize)>,
}

pub fn plural(k: usize) -> String {
    format!("{k} {}", if k == 1 { "word" } else { "words" })
}

/// Run a format on `spans` as its key would. Gives the paragraphs before,
/// from the first one's; None when it changed nothing.
pub fn apply_format(e: &mut Editor, f: &Format, spans: &[(Pos, Pos)], strip: bool) -> Option<Vec<Para>> {
    let (first, last) = (spans.first()?.0.para, spans.last()?.1.para);
    let before = e.doc.paras[first..=last].to_vec();
    let depth = e.undo_depth();
    let run = |e: &mut Editor| {
        if f.id == "applyHighlight" {
            let pen = e.highlight_pen.clone();
            e.paint_toggle(false, pen.as_deref());
        } else {
            super::edit_cmd(e, f.id, strip);
        }
    };
    if let [(a, b)] = spans {
        e.sel = Selection { anchor: *a, head: *b };
        run(e);
    } else {
        e.sel = Selection::caret(spans[0].0);
        e.shadow.matches = spans.to_vec();
        e.run_on_shadow(run);
        e.shadow = Default::default();
    }
    if pick::changed(&before, &e.doc.paras[first..=last], first).is_empty() {
        e.undo_join(depth);
        return None;
    }
    e.undo_join(depth + 1);
    e.sel = Selection::caret(spans.last()?.1);
    Some(before)
}

impl Modes {
    /// The precision key is on.
    fn exact(&self) -> bool {
        self.precise.on()
    }

    fn phrases(&self) -> bool {
        self.chunk.on() && !self.exact()
    }

    fn release(&mut self) {
        self.precise.down = false;
        self.chunk.down = false;
    }

    fn unlatch(&mut self) {
        self.precise.latched = false;
        self.chunk.latched = false;
    }

    pub fn count_key(&mut self, on: bool, hat: bool) {
        if on {
            self.tally[hat as usize].keys += 1;
        }
    }

    pub fn count_notches(&mut self, on: bool, hat: bool, n: i32) {
        if on {
            self.tally[hat as usize].notches += n.unsigned_abs();
        }
    }

    fn rows(&self) -> Vec<[String; 3]> {
        let per = |a: u32, b: u32| if b == 0 { "\u{2014}".to_string() } else { format!("{:.1}", a as f32 / b as f32) };
        let [h, t] = &self.tally;
        let row = |l: &str, a: String, b: String| [l.to_string(), a, b];
        vec![
            row("Spans formatted", h.spans.to_string(), t.spans.to_string()),
            row("Words per span", per(h.words, h.spans), per(t.words, t.spans)),
            row("Keys per span", per(h.keys, h.spans), per(t.keys, t.spans)),
            row("Wheel notches per span", per(h.notches, h.spans), per(t.notches, t.spans)),
            row("Ends moved after formatting", h.nudges.to_string(), "\u{2014}".into()),
            row("Undone within 2 seconds", h.undone.to_string(), t.undone.to_string()),
        ]
    }

    /// Scroll `e` so that `dy` more has gone by, smoothly.
    pub fn glide_by(&mut self, e: &mut Editor, dy: f32, still: bool, now: f64) {
        let at = e.pick_scroll();
        if still {
            self.glide = None;
            e.pick_scroll_by(dy);
            return;
        }
        match &mut self.glide {
            Some(g) if g.editor == e.id && (at - g.wrote).abs() <= 1.5 => g.target = at + dy,
            g => *g = Some(Glide { editor: e.id, pos: at, target: at + dy, wrote: at, last: now }),
        }
    }

    pub fn gliding(&self, id: Id) -> bool {
        self.glide.as_ref().is_some_and(|g| g.editor == id)
    }

    fn step_glide(&mut self, e: &mut Editor, now: f64, ctx: &egui::Context) {
        let Some(g) = self.glide.as_mut().filter(|g| g.editor == e.id) else { return };
        let at = e.pick_scroll();
        if (at - g.wrote).abs() > 1.5 {
            // Someone scrolled, or there is no more to scroll.
            self.glide = None;
            return;
        }
        let dt = ((now - g.last) * 1000.0).clamp(1.0, 64.0) as f32;
        g.last = now;
        g.pos += (g.target - g.pos) * (1.0 - (-dt / 60.0).exp());
        let done = (g.target - g.pos).abs() < 0.5;
        let to = if done { g.target } else { g.pos }.max(0.0);
        e.pick_scroll_by(to - at);
        g.wrote = to;
        if done {
            self.glide = None;
        }
        ctx.request_repaint();
    }

    /// Mark what a format just did, over the text.
    pub fn mark(&mut self, e: &Editor, ranges: &[(Pos, Pos)], ink: Option<Ink>, now: f64) {
        self.ink.extend(ranges.iter().map(|r| Mark { editor: e.id, from: r.0, to: r.1, ink, at: now }));
    }
}

impl Bars {
    pub fn clear(&mut self) {
        self.drawn.clear();
    }

    pub fn paint(&mut self, p: &egui::Painter, t: &Tokens, want: Vec<Rect>, forward: bool, still: bool, now: f64) -> bool {
        let dt = ((now - self.at) * 1000.0).clamp(0.0, 64.0) as f32;
        self.at = now;
        let share = if still { 1.0 } else { 1.0 - (-dt / 22.0).exp() };
        let fresh = self.drawn.is_empty();
        let mut moving = false;
        let old = std::mem::take(&mut self.drawn);
        for w in want {
            let w = w.expand2(vec2(1.0, 0.0));
            let from = old.iter().find(|r| (r.min.y - w.min.y).abs() < 4.0).copied().unwrap_or_else(|| {
                if fresh { w } else if forward { w.with_max_x(w.min.x) } else { w.with_min_x(w.max.x) }
            });
            let to = |a: f32, b: f32| if (b - a).abs() < 0.4 { b } else { a + (b - a) * share };
            let r = Rect::from_min_max(pos2(to(from.min.x, w.min.x), w.min.y), pos2(to(from.max.x, w.max.x), w.max.y));
            moving |= r != w;
            p.rect_filled(r, 3.0, t.accent.gamma_multiply(0.26));
            self.drawn.push(r);
        }
        moving
    }
}

impl App {
    fn still(&self) -> bool {
        match self.settings.prefs.reduce_motion.as_str() {
            "on" => true,
            "off" => false,
            _ => chrome::os_reduce_motion(),
        }
    }

    pub(super) fn tab_of(&self, id: Option<Id>) -> Option<usize> {
        self.tabs.iter().position(|t| Some(t.editor.id) == id)
    }

    /// The document that has the keyboard.
    fn typing_in(&self, ctx: &egui::Context) -> Option<usize> {
        match ctx.memory(|m| m.focused()) {
            Some(f) => self.tabs.iter().position(|t| t.editor.owns_focus(f)),
            None => (self.active < self.tabs.len()).then_some(self.active),
        }
    }

    pub(super) fn toggle_hover(&mut self, ctx: &egui::Context) {
        if self.modes.armed == Armed::Hover {
            self.disarm();
            return;
        }
        self.disarm();
        self.paintbrush = None;
        self.modes.armed = Armed::Hover;
        self.modes.win = self.win_id;
        self.modes.hover = Hover::default();
        self.modes.bar.spoken = "Hover select on".into();
        ctx.request_repaint();
    }

    /// Turn off whichever mode is on.
    pub(super) fn disarm(&mut self) {
        match self.modes.armed {
            Armed::No => return,
            Armed::Hover => self.hover_drop(false),
            Armed::Hat => self.hat_leave(),
        }
        self.modes.armed = Armed::No;
        self.modes.release();
        self.modes.unlatch();
        self.modes.bar.hide();
        self.modes.bars.clear();
        self.modes.lens = Lens::default();
        for t in self.tabs.iter_mut().chain(self.others.iter_mut().flat_map(|w| w.tabs.iter_mut())) {
            let e = &mut t.editor;
            (e.picking, e.pick_open, e.pick_dragged, e.drag_exact, e.runway) = (false, false, false, false, 0.0);
        }
    }

    /// Keys and the wheel, before anything else reads them.
    pub(super) fn modes_input(&mut self, ctx: &egui::Context) {
        if !std::mem::replace(&mut self.modes.begun, true) && self.settings.prefs.modes.arm_on_open {
            self.toggle_hover(ctx);
        }
        let now = ctx.input(|i| i.time);
        let drag = self.tabs.iter().any(|t| t.editor.drag_selecting(ctx));
        let drag_key = Slot::chord(&self.settings.prefs.modes.drag_key);
        let drag = drag && drag_key.by != By::None;
        if self.modes.dragging && !drag {
            self.modes.dragging = false;
            self.modes.release();
            self.modes.unlatch();
        }
        let here = self.modes.armed != Armed::No && self.modes.win == self.win_id;
        if !here && !drag {
            return;
        }
        let latches = self.settings.prefs.modes.latches;
        let (mods, focused) = ctx.input(|i| (i.modifiers, i.viewport().focused != Some(false)));
        let hs = slots(&self.settings.prefs.modes);
        let chunk = Slot::chord(&self.settings.prefs.modes.chunk_key);
        let precision = if drag { &drag_key } else { &hs[0] };
        if !focused || precision.let_go(mods) {
            self.modes.precise.down = false;
        }
        if !focused || chunk.let_go(mods) {
            self.modes.chunk.down = false;
        }
        // A find box or comment field keeps its own keys.
        let typing = self.typing_in(ctx);
        let events = ctx.input(|i| i.events.clone());
        let mut keep = Vec::with_capacity(events.len());
        let (mut eaten, mut wheel) = (false, false);
        for ev in events {
            let take = match &ev {
                Event::Key { key, physical_key, pressed, repeat, modifiers } => {
                    let p = Press { key: *key, place: physical_key.unwrap_or(*key), mods: *modifiers, down: *pressed, repeat: *repeat };
                    if !p.down {
                        if precision.released(&p) {
                            self.modes.precise.down = false;
                        }
                        if chunk.released(&p) {
                            self.modes.chunk.down = false;
                        }
                        false
                    } else if drag && drag_key.is(&p) {
                        if !p.repeat {
                            self.modes.dragging = true;
                            self.modes.precise.press(latches);
                        }
                        eaten = true;
                        true
                    } else {
                        eaten = here
                            && typing.is_some()
                            && match self.modes.armed {
                                Armed::Hover => self.hover_key(p, &hs, &chunk, now, ctx),
                                Armed::Hat => self.hat_key(p, now, ctx),
                                Armed::No => false,
                            };
                        eaten
                    }
                }
                Event::Text(_) | Event::Ime(_) => eaten || (here && typing.is_some() && self.typing_locked(&hs)),
                Event::MouseWheel { unit, delta, modifiers } if here && !modifiers.command && !modifiers.ctrl => {
                    let w = match unit {
                        egui::MouseWheelUnit::Point => Wheel { dx: -delta.x, dy: -delta.y, notches: None, time: now },
                        u => {
                            let n = if *u == egui::MouseWheelUnit::Page { -delta.y * 3.0 } else { -delta.y };
                            // Acceleration makes one slow notch a small part of a line.
                            let n = if n != 0.0 && n.abs() < 1.0 { n.signum() } else { n.round() };
                            Wheel { dx: -delta.x, dy: -delta.y, notches: Some(n), time: now }
                        }
                    };
                    let took = match self.modes.armed {
                        Armed::Hover => self.hover_wheel(w, now),
                        Armed::Hat => self.hat_wheel(w, now),
                        Armed::No => false,
                    };
                    wheel |= took;
                    took
                }
                _ => false,
            };
            if !take {
                keep.push(ev);
            }
        }
        if wheel {
            self.modes.wheel_until = now + 0.25;
        }
        ctx.input_mut(|i| {
            i.events = keep;
            if now < self.modes.wheel_until {
                i.smooth_scroll_delta = egui::Vec2::ZERO;
                i.raw_scroll_delta = egui::Vec2::ZERO;
            }
        });
    }

    fn typing_locked(&self, hs: &[Slot; 4]) -> bool {
        match self.modes.armed {
            Armed::Hat => true,
            Armed::Hover => matches!(self.modes.hover.phase, Phase::Pending { .. }) || hs.iter().any(|s| s.printing),
            Armed::No => false,
        }
    }

    /// A key while hover select is on. True: it was for the mode.
    fn hover_key(&mut self, p: Press, hs: &[Slot; 4], chunk: &Slot, now: f64, ctx: &egui::Context) -> bool {
        let tally = self.settings.prefs.modes.tally;
        let latches = self.settings.prefs.modes.latches;
        if let Some(i) = hs.iter().position(|s| s.is(&p)) {
            if p.repeat {
                return true;
            }
            self.modes.count_key(tally, false);
            self.modes.bar.press(i, now);
            if i == 0 {
                self.modes.precise.press(latches);
                self.modes.hover.hit = None;
            } else {
                self.hover_format(i - 1, now, ctx);
            }
            return true;
        }
        let pending = matches!(self.modes.hover.phase, Phase::Pending { .. });
        let idle = matches!(self.modes.hover.phase, Phase::Idle);
        if chunk.is(&p) && (pending || (p.repeat && self.modes.chunk.on())) {
            if !p.repeat {
                self.modes.chunk.press(latches);
                self.modes.count_key(tally, false);
                self.modes.bar.press(4, now);
            }
            return true;
        }
        if p.key == Key::Escape && !p.chorded() && !idle {
            if pending { self.hover_drop(true) } else { self.end_stacking() }
            return true;
        }
        if pending && !p.chorded() && p.key == Key::Q {
            if !p.repeat {
                self.hover_drop(true);
            }
            return true;
        }
        if matches!(self.modes.hover.phase, Phase::Stacking { .. }) {
            self.end_stacking();
        }
        if p.types() && self.typing_locked(hs) {
            self.modes.bar.nudge(now);
            return true;
        }
        false
    }

    fn end_stacking(&mut self) {
        let h = &mut self.modes.hover;
        h.applied.clear();
        h.stack = None;
        if matches!(h.phase, Phase::Stacking { .. }) {
            h.phase = Phase::Idle;
            h.editor = None;
        }
    }

    /// Close the open span; `restore` puts the cursor back.
    fn hover_drop(&mut self, restore: bool) {
        let i = self.tab_of(self.modes.hover.editor);
        if let (Phase::Pending { before, .. }, Some(i), true) = (&self.modes.hover.phase, i, restore) {
            let e = &mut self.tabs[i].editor;
            let fit = |p: Pos| {
                let k = p.para.min(e.doc.paras.len() - 1);
                Pos::new(k, p.offset.min(e.doc.paras[k].len()))
            };
            e.sel = Selection { anchor: fit(before.anchor), head: fit(before.head) };
        }
        if let Some(i) = i {
            let e = &mut self.tabs[i].editor;
            (e.picking, e.pick_open) = (false, false);
        }
        let h = &mut self.modes.hover;
        h.phase = Phase::Idle;
        h.editor = None;
        h.stack = None;
        h.applied.clear();
        self.span_closed();
    }

    fn span_closed(&mut self) {
        let h = &mut self.modes.hover;
        h.wheel_hold = None;
        h.sticky = false;
        h.dwell = None;
        h.texts = Vec::new();
        h.reader.reset();
        self.modes.unlatch();
        self.modes.bars.clear();
    }

    fn hover_format(&mut self, slot: usize, now: f64, ctx: &egui::Context) {
        match self.modes.hover.phase {
            Phase::Pending { .. } => return self.hover_commit(slot, now),
            Phase::Stacking { span, .. } => return self.hover_restack(span, slot, now),
            Phase::Idle => {}
        }
        // A selection made some other way: the key is just its format's key.
        if let Some(i) = self.typing_in(ctx) {
            let e = &self.tabs[i].editor;
            if !e.locked() && (!e.sel.is_empty() || !e.shadow.matches.is_empty()) {
                let was = std::mem::replace(&mut self.active, i);
                self.exec(FORMATS[slot].id, ctx);
                if self.active == i {
                    self.active = was;
                }
                return;
            }
        }
        let target = self.modes.over.and_then(|id| self.tab_of(Some(id))).and_then(|i| self.point_at(i, false).map(|h| (i, h))).filter(|(_, h)| !h.beyond);
        let Some((i, hit)) = target.filter(|(i, _)| !self.tabs[*i].editor.locked()) else { return self.modes.bar.refuse(now) };
        let exact = self.modes.exact();
        let e = &mut self.tabs[i].editor;
        let Some(anchor) = Anchor::at(&e.doc, hit.span.from, exact) else { return self.modes.bar.refuse(now) };
        let before = e.sel;
        let (a, b) = anchor.span(anchor.point);
        e.sel = Selection { anchor: a, head: b };
        (e.picking, e.pick_open) = (true, true);
        e.request_focus = true;
        self.end_stacking();
        let h = &mut self.modes.hover;
        let e = &self.tabs[i].editor;
        h.editor = Some(e.id);
        h.slot = slot;
        h.sticky = false;
        h.stamp = e.pick_stamp();
        h.texts = e.doc.paras.iter().map(|p| p.text()).collect();
        h.phase = Phase::Pending { anchor, head: anchor.point, before };
        self.modes.bars.clear();
        self.modes.bar.spoken = "Span started".into();
    }

    /// What the pointer is on in document `i`.
    fn point_at(&self, i: usize, pending: bool) -> Option<Hit> {
        let e = &self.tabs[i].editor;
        let h = &self.modes.hover;
        let p = &self.settings.prefs.modes;
        let was = h.hit.filter(|w| w.0 == e.id && !self.modes.exact()).map(|w| w.1);
        let grip = match p.grip.as_str() {
            "light" => 0.22,
            "firm" => 0.45,
            _ => 0.0,
        } + if pending && h.sticky { 0.35 } else { 0.0 };
        e.pick_hit(self.modes.ptr, self.modes.exact(), was, Hold { grip, line: pending }, &self.settings.display)
    }

    /// What is said and shown after a format ran, and its direction.
    pub(super) fn format_report(&mut self, i: usize, before: &[Para], span: (Pos, Pos), f: &Format, again: bool, now: f64) -> (String, usize, i32) {
        let only = self.settings.highlight_underlined_only;
        let e = &self.tabs[i].editor;
        let after = &e.doc.paras[span.0.para..=span.1.para];
        let changed = pick::changed(before, after, span.0.para);
        let dir = direction(before, after, f.bit);
        let total = pick::count_words(&e.doc, span.0, span.1);
        let text = if dir < 0 {
            format!("{} removed from {}", f.name, plural(total))
        } else if f.bit == pick::HIGHLIGHT && only {
            let (_, got) = pick::words_carrying(&e.doc, span.0, span.1, f.bit);
            if got < total { format!("{} {got} of {}: the underlined ones", f.past, plural(total)) } else { format!("{} {}", f.past, plural(total)) }
        } else if again {
            f.past.to_string()
        } else {
            format!("{} {}", f.past, plural(total))
        };
        let e = &self.tabs[i].editor;
        self.modes.mark(e, if changed.is_empty() { std::slice::from_ref(&span) } else { &changed }, f.ink, now);
        (text, total, dir)
    }

    pub(super) fn refusal(&self, f: &Format) -> &'static str {
        if f.bit == pick::HIGHLIGHT && self.settings.highlight_underlined_only { "Nothing underlined here to highlight." } else { "Nothing to change here." }
    }

    /// Count a formatted span, and note it in case it is undone right away.
    pub(super) fn count_span(&mut self, i: usize, hat: bool, words: usize, now: f64) {
        if self.settings.prefs.modes.tally {
            let t = &mut self.modes.tally[hat as usize];
            t.spans += 1;
            t.words += words as u32;
            let e = &self.tabs[i].editor;
            self.modes.last_format = Some((hat as usize, now, e.id, e.undo_depth()));
        }
    }

    fn hover_commit(&mut self, slot: usize, now: f64) {
        let Some(i) = self.tab_of(self.modes.hover.editor) else { return };
        let Phase::Pending { anchor, head, .. } = self.modes.hover.phase else { return };
        let (a, b) = anchor.span(head);
        let span = (a.min(b), a.max(b));
        if span.0 == span.1 {
            self.hover_drop(true);
            return self.modes.bar.refuse(now);
        }
        let strip = self.settings.strip_highlight_on_clear;
        let f = &FORMATS[slot];
        let e = &mut self.tabs[i].editor;
        let keep = e.sel;
        // Everything its end can move to later.
        let reach = pick::reach(&e.doc, anchor.point.para);
        let (first, last) = (reach.first().map_or(span.0.para, |x| x.para).min(span.0.para), reach.last().map_or(span.1.para, |x| x.para).max(span.1.para));
        let all = e.doc.paras[first..=last].to_vec();
        let depth = e.undo_depth();
        let Some(before) = apply_format(e, f, &[span], strip) else {
            e.sel = keep;
            let why = self.refusal(f);
            self.modes.bar.refuse(now);
            return self.modes.bar.flash(format!("{why} The span is still open."), now);
        };
        (e.picking, e.pick_open) = (false, false);
        let depth = depth.min(e.undo_depth() - 1);
        let (text, words, dir) = self.format_report(i, &before, span, f, false, now);
        self.modes.bar.spoken = text;
        self.count_span(i, false, words, now);
        self.span_closed();
        let stamp = self.tabs[i].editor.pick_stamp();
        let h = &mut self.modes.hover;
        h.stack = Some(Stack { first, before: all, depth, stamp, slots: vec![slot], dirs: vec![(slot, dir)] });
        h.applied = vec![slot];
        h.phase = Phase::Stacking { anchor: Some(anchor), head, span };
        self.stack_again(now);
    }

    fn hover_restack(&mut self, span: (Pos, Pos), slot: usize, now: f64) {
        let Some(i) = self.tab_of(self.modes.hover.editor) else { return self.end_stacking() };
        let strip = self.settings.strip_highlight_on_clear;
        let f = &FORMATS[slot];
        let e = &mut self.tabs[i].editor;
        let same = e.pick_stamp();
        let keep = e.sel;
        let Some(before) = apply_format(e, f, &[span], strip) else {
            e.sel = keep;
            let stamp = e.pick_stamp();
            if let Some(s) = &mut self.modes.hover.stack {
                s.stamp = stamp;
            }
            let why = self.refusal(f);
            self.modes.bar.refuse(now);
            self.modes.bar.flash(why, now);
            return self.stack_again(now);
        };
        let (text, _, dir) = self.format_report(i, &before, span, f, true, now);
        self.modes.bar.spoken = text;
        let stamp = self.tabs[i].editor.pick_stamp();
        let h = &mut self.modes.hover;
        h.stack = h.stack.take().filter(|s| s.stamp == same).map(|mut s| {
            s.stamp = stamp;
            if !s.slots.contains(&slot) {
                s.slots.push(slot);
            }
            s.dirs.retain(|d| d.0 != slot);
            s.dirs.push((slot, dir));
            s
        });
        h.applied.push(slot);
        self.stack_again(now);
    }

    fn stack_again(&mut self, now: f64) {
        let s = self.settings.prefs.modes.stack_seconds.max(0.0);
        if s == 0.0 {
            return self.end_stacking();
        }
        self.modes.hover.stack_until = now + s as f64;
        self.modes.hover.stack_from = self.modes.ptr;
    }

    /// The words a span can step over, from the card it is in.
    fn with_phrases<R>(&mut self, i: usize, para: usize, f: impl FnOnce(&Phrases) -> R) -> R {
        let e = &self.tabs[i].editor;
        let key = e.pick_stamp();
        let h = &mut self.modes.hover;
        if !h.phrases.as_ref().is_some_and(|p| p.0 == key && p.1 == para) {
            h.phrases = Some((key, para, Phrases::new(pick::reach(&e.doc, para))));
        }
        f(&h.phrases.as_ref().unwrap().2)
    }

    fn step_head(&mut self, i: usize, anchor: &Anchor, head: Pos, steps: i32, unit: Step) -> Option<Pos> {
        self.with_phrases(i, anchor.point.para, |p| {
            let mut at = head;
            for _ in 0..steps.abs() {
                match p.step(anchor, at, steps > 0, unit) {
                    Some(n) => at = n,
                    None => break,
                }
            }
            (at != head).then_some(at)
        })
    }

    /// The wheel over an open span moves its end; true when it did.
    fn hover_wheel(&mut self, w: Wheel, now: f64) -> bool {
        let Some(i) = self.tab_of(self.modes.hover.editor) else { return false };
        if self.modes.over != self.modes.hover.editor {
            return false;
        }
        let prefs = self.settings.prefs.modes.clone();
        let read = |m: &mut Modes| m.hover.reader.read(w, &prefs.wheel, prefs.wheel_step);
        match self.modes.hover.phase {
            Phase::Pending { anchor, head, before } => {
                let Some(steps) = read(&mut self.modes) else { return false };
                if steps == 0 {
                    return true;
                }
                let unit = if self.modes.exact() { Step::Letter } else if self.modes.phrases() { Step::Phrase } else { Step::Word };
                let Some(to) = self.step_head(i, &anchor, head, steps, unit) else {
                    self.modes.bar.refuse(now);
                    return true;
                };
                self.modes.count_notches(prefs.tally, false, steps);
                let h = &mut self.modes.hover;
                h.wheel_hold = Some(self.modes.ptr);
                h.sticky = false;
                h.phase = Phase::Pending { anchor, head: to, before };
                self.keep_in_view(i, to, now);
                true
            }
            Phase::Stacking { anchor: Some(anchor), head, .. } if prefs.nudge && self.modes.hover.stack.as_ref().is_some_and(|s| s.stamp == self.tabs[i].editor.pick_stamp()) => {
                let Some(steps) = read(&mut self.modes) else { return false };
                if steps != 0 && !self.hover_nudge(i, anchor, head, steps, now) {
                    self.modes.bar.refuse(now);
                }
                true
            }
            _ => false,
        }
    }

    /// Move the end of the words just formatted.
    fn hover_nudge(&mut self, i: usize, anchor: Anchor, head: Pos, steps: i32, now: f64) -> bool {
        let unit = if self.modes.exact() { Step::Letter } else { Step::Word };
        let Some(to) = self.step_head(i, &anchor, head, steps, unit) else { return false };
        let (a, b) = anchor.span(to);
        let span = (a.min(b), a.max(b));
        if span.0 == span.1 {
            return false;
        }
        let strip = self.settings.strip_highlight_on_clear;
        let Some(mut s) = self.modes.hover.stack.take() else { return false };
        let e = &mut self.tabs[i].editor;
        let last = s.first + s.before.len();
        if span.0.para < s.first || span.1.para >= last {
            self.modes.hover.stack = Some(s);
            return false;
        }
        let (was, sel) = (e.doc.paras[s.first..last].to_vec(), e.sel);
        e.pick_restore(s.first, &s.before);
        let mut last_ink = None;
        let mut flipped = false;
        for &slot in &s.slots {
            let f = &FORMATS[slot];
            let Some(before) = apply_format(e, f, &[span], strip) else { continue };
            let dir = direction(&before, &e.doc.paras[span.0.para..=span.1.para], f.bit);
            let old = s.dirs.iter().find(|d| d.0 == slot).map_or(0, |d| d.1);
            if old != 0 && dir != 0 && old != dir {
                flipped = true;
                break;
            }
            last_ink = Some(f.ink);
        }
        e.undo_join(s.depth + 1);
        let Some(ink) = last_ink.filter(|_| !flipped) else {
            e.pick_restore(s.first, &was);
            e.sel = sel;
            s.stamp = e.pick_stamp();
            self.modes.hover.stack = Some(s);
            if flipped {
                self.modes.bar.flash("The end cannot move there: the formatting next to it would flip.", now);
            }
            return false;
        };
        e.sel = Selection::caret(span.1);
        s.stamp = e.pick_stamp();
        let changed = pick::changed(&was, &e.doc.paras[s.first..last], s.first);
        let words = pick::count_words(&e.doc, span.0, span.1);
        let depth = e.undo_depth();
        let id = e.id;
        self.modes.mark(&self.tabs[i].editor, &changed, ink, now);
        self.modes.bar.spoken = format!("The span is now {}", plural(words));
        if self.settings.prefs.modes.tally {
            self.modes.count_notches(true, false, steps);
            self.modes.tally[0].nudges += 1;
            self.modes.last_format = Some((0, now, id, depth));
        }
        self.modes.hover.stack = Some(s);
        self.modes.hover.phase = Phase::Stacking { anchor: Some(anchor), head: to, span };
        self.stack_again(now);
        self.keep_in_view(i, to, now);
        true
    }

    fn keep_in_view(&mut self, i: usize, p: Pos, now: f64) {
        let still = self.still();
        let e = &mut self.tabs[i].editor;
        let (Some(c), Some((v, _))) = (e.pick_caret(p, &self.settings.display), e.drawn) else { return };
        let line = c.height().max(12.0);
        let dy = if c.max.y > v.max.y - 3.0 * line {
            c.min.y - (v.min.y + v.height() * 2.0 / 3.0)
        } else if c.min.y < v.min.y + 3.0 * line {
            c.min.y - (v.min.y + v.height() / 3.0)
        } else {
            return;
        };
        self.modes.glide_by(e, dy, still, now);
    }

    /// After the documents drew: follow the pointer and draw.
    pub(super) fn modes_frame(&mut self, ctx: &egui::Context) {
        let (now, dt, ptr, down) = ctx.input(|i| (i.time, i.stable_dt.min(0.064), i.pointer.latest_pos(), i.pointer.primary_down()));
        let still = self.still();
        let t = chrome::tokens(ctx);
        let exact = self.modes.exact();
        for t in &mut self.tabs {
            t.editor.drag_exact = exact;
        }
        self.quick_undo(now);
        self.paint_ink(ctx, &t, still, now);
        if self.modes.armed == Armed::No {
            self.modes.glide = None;
            return;
        }
        // The document the pointer is over, unless something floats there.
        let over = ptr.filter(|p| ctx.input(|i| i.pointer.has_pointer()) && ctx.layer_id_at(*p).is_none_or(|l| l.order == egui::Order::Background));
        let over = over.and_then(|p| self.tabs.iter().position(|t| t.editor.pick_view(ctx).is_some_and(|r| r.contains(p))));
        let moved = ptr.is_some_and(|p| p != self.modes.ptr);
        if self.modes.win != self.win_id {
            // The window the pointer is used in takes the mode over.
            if self.modes.armed == Armed::Hover && moved && over.is_some() && self.modes.hover.editor.is_none() {
                self.modes.win = self.win_id;
            } else {
                return;
            }
        }
        if let Some(p) = ptr {
            let dy = p.y - self.modes.ptr.y;
            if dy > 0.5 {
                self.modes.toward.0 = now;
            } else if dy < -0.5 {
                self.modes.toward.1 = now;
            }
            self.modes.ptr = p;
        }
        self.modes.over = over.map(|i| self.tabs[i].editor.id);
        for k in 0..self.tabs.len() {
            let e = &mut self.tabs[k].editor;
            self.modes.step_glide(e, now, ctx);
        }
        let (pane, model) = match self.modes.armed {
            Armed::Hover => self.hover_frame(ctx, &t, over, down, still, now, dt),
            _ => self.hat_frame(ctx, &t, still, now),
        };
        let Some(k) = pane.filter(|k| self.tabs[*k].editor.pick_view(ctx).is_some()) else { return };
        let mut model = model;
        let p = &self.settings.prefs.modes;
        model.compact = !p.key_display;
        model.highlight = self.settings.display.highlight_swatch();
        model.tally = p.tally.then(|| self.modes.rows());
        let view = self.tabs[k].editor.drawn.map_or(Rect::NOTHING, |d| d.0);
        let (hit, room) = self.modes.bar.show(ctx, Id::new(("mode-bar", self.win_id)), view, self.pills.tray, &model, still);
        for (n, t) in self.tabs.iter_mut().enumerate() {
            t.editor.runway = if n == k { room } else { 0.0 };
        }
        match hit {
            Some(Pressed::Close) => {
                self.disarm();
                ctx.request_repaint();
            }
            Some(Pressed::Settings) => {
                self.show_settings = true;
                self.settings_jump = Some("Selecting without dragging");
            }
            None => {}
        }
    }

    /// An undo right after a format counts in the tally.
    fn quick_undo(&mut self, now: f64) {
        let Some((mode, at, id, depth)) = self.modes.last_format else { return };
        let Some(i) = self.tab_of(Some(id)) else { return };
        let e = &self.tabs[i].editor;
        if e.undo_depth() < depth && e.can_redo() {
            if now - at <= 2.0 {
                self.modes.tally[mode].undone += 1;
            }
            self.modes.last_format = None;
        } else if now - at > 2.0 {
            self.modes.last_format = None;
        }
    }

    fn paint_ink(&mut self, ctx: &egui::Context, t: &Tokens, still: bool, now: f64) {
        self.modes.ink.retain(|m| !still && now - m.at < if m.ink == Some(Ink::Highlight) { 0.26 } else { 0.38 });
        for m in &self.modes.ink {
            let Some(tab) = self.tabs.iter().find(|t| t.editor.id == m.editor) else { continue };
            let Some(view) = tab.editor.pick_view(ctx) else { continue };
            let p = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(view);
            let life = if m.ink == Some(Ink::Highlight) { 0.26 } else { 0.38 };
            let k = ((now - m.at) / life) as f32;
            let a = if k < 0.45 { 1.0 } else { 1.0 - (k - 0.45) / 0.55 };
            for r in tab.editor.pick_rects(m.from, m.to, &self.settings.display) {
                let r = r.expand2(vec2(1.0, 0.0));
                match m.ink {
                    Some(Ink::Underline) => {
                        let sweep = (((now - m.at) / 0.16) as f32).min(1.0);
                        p.rect_filled(Rect::from_min_max(pos2(r.min.x, r.max.y - 2.0), pos2(r.min.x + r.width() * sweep, r.max.y)), 0.0, t.accent.gamma_multiply(a));
                    }
                    Some(Ink::Emphasis) => {
                        p.rect_stroke(r, 3.0, Stroke::new(2.0_f32, t.accent.gamma_multiply(a)), StrokeKind::Inside);
                    }
                    _ => {
                        p.rect_filled(r, 3.0, t.bg.gamma_multiply(0.7 * a));
                    }
                }
            }
            ctx.request_repaint();
        }
    }

    #[allow(clippy::too_many_arguments)]
    fn hover_frame(&mut self, ctx: &egui::Context, t: &Tokens, over: Option<usize>, down: bool, still: bool, now: f64, dt: f32) -> (Option<usize>, Model) {
        let mut span_in = self.tab_of(self.modes.hover.editor);
        self.hover_sync(span_in);
        if self.modes.hover.editor.is_none() {
            span_in = None;
        }
        if let (Phase::Stacking { .. }, true) = (&self.modes.hover.phase, now >= self.modes.hover.stack_until || self.modes.ptr.distance(self.modes.hover.stack_from) > 6.0) {
            self.end_stacking();
        }
        let ptr = self.modes.ptr;
        if let (Phase::Pending { .. }, Some(i)) = (&self.modes.hover.phase, span_in) {
            self.modes.lens.shown = false;
            self.follow(i, over, down);
            let Phase::Pending { anchor, head, .. } = self.modes.hover.phase else { unreachable!() };
            let (a, b) = anchor.span(head);
            let e = &mut self.tabs[i].editor;
            e.sel = Selection { anchor: a, head: b };
            if let Some(view) = e.pick_view(ctx) {
                let p = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(view);
                let boxes = e.pick_rects(a.min(b), a.max(b), &self.settings.display);
                if self.modes.bars.paint(&p, t, boxes, b >= a, still, now) {
                    ctx.request_repaint();
                }
                // Near the top or bottom, moving toward it: scroll on.
                let edge = |d: f32| (20.0 * (d / 44.0).min(1.0)).max(1.0) * dt * 60.0;
                let dy = if self.modes.hover.wheel_hold.is_some() || over != Some(i) {
                    0.0
                } else if ptr.y < view.min.y + 44.0 && now - self.modes.toward.1 <= 0.3 {
                    -edge(view.min.y + 44.0 - ptr.y)
                } else if ptr.y > view.max.y - 44.0 && now - self.modes.toward.0 <= 0.3 {
                    edge(ptr.y - (view.max.y - 44.0))
                } else {
                    0.0
                };
                if dy != 0.0 {
                    self.tabs[i].editor.pick_scroll_by(dy);
                    ctx.request_repaint();
                }
                self.dwell(ctx, t, &p, i, anchor, head, down, still, now);
            }
        } else {
            let hit = over.filter(|i| !self.tabs[*i].editor.locked()).and_then(|i| self.point_at(i, false).map(|h| (i, h)));
            self.modes.hover.hit = hit.filter(|h| !h.1.exact).map(|(i, h)| (self.tabs[i].editor.id, h.span));
            self.modes.hover.over_text = hit.is_some_and(|h| !h.1.beyond);
            let show = hit.filter(|h| !h.1.beyond && !down);
            self.paint_lens(ctx, t, show, still, now);
        }
        if matches!(self.modes.hover.phase, Phase::Stacking { .. }) {
            ctx.request_repaint_after(std::time::Duration::from_secs_f64((self.modes.hover.stack_until - now).max(0.0) + 0.01));
        }
        // The cursor says the mode is on, and which kind of end it places.
        if over.is_some() && ctx.output(|o| o.cursor_icon == egui::CursorIcon::Text) {
            let p = ctx.layer_painter(egui::LayerId::new(egui::Order::Foreground, Id::new("mode-cursor")));
            if self.modes.exact() {
                let c = ptr + vec2(8.0, 0.0);
                for (a, b) in [(vec2(0.0, -5.0), vec2(0.0, 5.0)), (vec2(-2.5, -5.0), vec2(2.5, -5.0)), (vec2(-2.5, 5.0), vec2(2.5, 5.0))] {
                    p.line_segment([c + a, c + b], Stroke::new(1.6_f32, t.accent));
                }
            } else {
                p.circle(ptr + vec2(8.0, 0.0), 3.2, t.accent, Stroke::new(1.0_f32, Color32::WHITE));
            }
        }
        let pane = over.or(span_in).or(self.typing_in(ctx)).or_else(|| self.tabs.iter().position(|t| t.editor.pick_view(ctx).is_some()));
        (pane, self.hover_model(ctx))
    }

    /// Catch up with changes made by someone or something else.
    fn hover_sync(&mut self, i: Option<usize>) {
        let Some(i) = i else {
            if self.modes.hover.editor.is_some() {
                self.hover_drop(false);
            }
            return;
        };
        let e = &mut self.tabs[i].editor;
        if std::mem::take(&mut e.pick_dragged) {
            return self.hover_drop(false);
        }
        let stamp = e.pick_stamp();
        match self.modes.hover.phase {
            Phase::Pending { anchor, head, before } => {
                if stamp == self.modes.hover.stamp {
                    let (a, b) = anchor.span(head);
                    if e.sel != (Selection { anchor: a, head: b }) && self.modes.hover.wheel_hold.is_none() {
                        // The cursor was moved: an arrow key, a search.
                        self.hover_drop(false);
                    }
                    return;
                }
                let old = &self.modes.hover.texts;
                let to = |p: Pos| pick::moved(old, &e.doc.paras, p);
                let next = (|| Some((Anchor { from: to(anchor.from)?, to: to(anchor.to)?, point: to(anchor.point)?, ..anchor }, to(head)?)))().filter(|(a, _)| a.exact || a.from < a.to);
                match next.filter(|_| !e.locked()) {
                    Some((anchor, head)) => {
                        let before = Selection { anchor: to(before.anchor).unwrap_or(anchor.from), head: to(before.head).unwrap_or(anchor.from) };
                        let (a, b) = anchor.span(head);
                        e.sel = Selection { anchor: a, head: b };
                        let texts = e.doc.paras.iter().map(|p| p.text()).collect();
                        let h = &mut self.modes.hover;
                        (h.texts, h.stamp) = (texts, stamp);
                        h.phase = Phase::Pending { anchor, head, before };
                    }
                    None => {
                        self.hover_drop(false);
                        self.modes.bar.spoken = "Span dropped: its text was deleted".into();
                    }
                }
            }
            Phase::Stacking { span, .. } => {
                let same = self.modes.hover.stack.as_ref().is_some_and(|s| s.stamp == stamp);
                if !same || e.sel != Selection::caret(span.1) {
                    self.end_stacking();
                }
            }
            Phase::Idle => {}
        }
    }

    /// The span's end goes where the pointer is.
    fn follow(&mut self, i: usize, over: Option<usize>, down: bool) {
        let ptr = self.modes.ptr;
        if down {
            // A click on an open span only takes the wheel's hold away.
            self.modes.hover.wheel_hold = None;
            return;
        }
        if let Some(h) = self.modes.hover.wheel_hold {
            if ptr.distance(h) <= 12.0 {
                return;
            }
            self.modes.hover.wheel_hold = None;
        }
        if over != Some(i) {
            return;
        }
        let Phase::Pending { anchor, head, before } = self.modes.hover.phase else { return };
        let exact = self.modes.exact();
        let mut to = None;
        if !exact && !anchor.exact {
            if let Some(h) = self.point_at(i, true) {
                self.modes.hover.hit = Some((self.tabs[i].editor.id, h.span));
                to = Some(if self.modes.phrases() {
                    self.with_phrases(i, anchor.point.para, |p| p.head_for(&anchor, h.span.from, h.span.to))
                } else if h.span.from >= anchor.to {
                    h.span.to
                } else if h.span.to <= anchor.from {
                    h.span.from
                } else {
                    anchor.point
                });
            } else {
                self.modes.hover.hit = None;
            }
        }
        let e = &self.tabs[i].editor;
        let Some(to) = to.or_else(|| {
            let v = e.drawn?.0;
            let p = e.pick_pos(pos2(ptr.x, ptr.y.clamp(v.min.y + 1.0, v.max.y - 1.0)), &self.settings.display)?;
            Some(anchor.head_for(&e.doc, p, exact))
        }) else {
            return;
        };
        if to == head {
            return;
        }
        let sticky = !exact && self.settings.prefs.modes.sticky_ends && self.with_phrases(i, anchor.point.para, |p| p.rests_on_boundary(&anchor, to));
        self.modes.hover.sticky = sticky;
        self.modes.hover.phase = Phase::Pending { anchor, head: to, before };
    }

    /// Resting on the last word can stand in for the key.
    #[allow(clippy::too_many_arguments)]
    fn dwell(&mut self, ctx: &egui::Context, t: &Tokens, p: &egui::Painter, i: usize, anchor: Anchor, head: Pos, down: bool, still: bool, now: f64) {
        let prefs = &self.settings.prefs.modes;
        if !prefs.dwell || down || anchor.holds(head) {
            self.modes.hover.dwell = None;
            return;
        }
        let ptr = self.modes.ptr;
        let wait = (prefs.dwell_seconds as f64).max(0.3);
        let (_, _, since) = match self.modes.hover.dwell {
            Some(d) if d.0 == head && d.1.distance(ptr) <= 5.0 => d,
            _ => *self.modes.hover.dwell.insert((head, ptr, now)),
        };
        if now - since >= wait {
            self.modes.hover.dwell = None;
            return self.hover_commit(self.modes.hover.slot, now);
        }
        ctx.request_repaint();
        let shown = now - since - 0.14;
        if shown <= 0.0 && !still {
            return;
        }
        if let Some(c) = self.tabs[i].editor.pick_caret(head, &self.settings.display) {
            let x = if head > anchor.to { c.min.x + 9.0 } else { c.min.x - 9.0 };
            let at = pos2(x, c.min.y);
            let a = if still { 1.0 } else { ((shown / 0.09) as f32).min(1.0) };
            p.circle(at, 5.25, t.bg.gamma_multiply(a), Stroke::new(1.5_f32, t.accent.gamma_multiply(a)));
            let fill = if still { 1.0 } else { (shown / (wait - 0.14)) as f32 };
            p.circle_filled(at, 4.5 * fill.clamp(0.0, 1.0), t.accent.gamma_multiply(a));
        }
    }

    /// The outline on the word pointed at. It slides from word to word.
    fn paint_lens(&mut self, ctx: &egui::Context, t: &Tokens, hit: Option<(usize, Hit)>, still: bool, now: f64) {
        let l = &mut self.modes.lens;
        let ease = |k: f64| 1.0 - (1.0 - k.clamp(0.0, 1.0) as f32).powi(3);
        let part = |l: &Lens| if still { 1.0 } else { ease((now - l.at) / 0.085) };
        let place = |l: &Lens, r: Rect| {
            let k = 1.0 - part(l);
            Rect::from_min_max(r.min + l.off.0 * k, r.max + l.off.1 * k)
        };
        let view;
        if let Some((i, h)) = hit {
            let e = &self.tabs[i].editor;
            let to = h.rect.expand2(if h.exact { vec2(0.0, 1.0) } else { vec2(3.0, 1.0) });
            let key = (e.id, h.span, h.exact);
            if l.to != Some(key) {
                let same_doc = l.shown && l.to.is_some_and(|o| o.0 == e.id && o.2 == h.exact);
                let was = place(l, l.rect.0);
                l.off = if same_doc { (was.min - to.min, was.max - to.max) } else { Default::default() };
                l.at = now;
                l.to = Some(key);
            }
            if !std::mem::replace(&mut l.shown, true) {
                l.fade = now;
            }
            l.rect = Rect0(to);
            view = e.pick_view(ctx);
        } else {
            if std::mem::replace(&mut l.shown, false) {
                l.fade = now;
            }
            view = l.to.and_then(|k| self.tabs.iter().find(|t| t.editor.id == k.0)).and_then(|t| t.editor.pick_view(ctx));
        }
        let gone = if still { 1.0 } else { ((now - l.fade) / 0.11).clamp(0.0, 1.0) as f32 };
        let a = if l.shown { gone } else { 1.0 - gone };
        if a <= 0.0 {
            l.to = None;
            return;
        }
        let Some(view) = view else { return };
        let r = place(l, l.rect.0);
        let p = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(view);
        if l.to.is_some_and(|k| k.2) {
            p.rect_filled(r, 1.0, t.accent.gamma_multiply(a));
        } else {
            p.rect(r, 4.0, t.accent.gamma_multiply(0.12 * a), Stroke::new(1.5_f32, t.accent.gamma_multiply(0.7 * a)), StrokeKind::Inside);
        }
        if gone < 1.0 || part(l) < 1.0 {
            ctx.request_repaint();
        }
    }

    fn hover_model(&self, ctx: &egui::Context) -> Model {
        let prefs = &self.settings.prefs.modes;
        let hs = slots(prefs);
        let h = &self.modes.hover;
        let (pending, stacking) = (matches!(h.phase, Phase::Pending { .. }), matches!(h.phase, Phase::Stacking { .. }));
        let exact = self.modes.exact();
        let phrases = self.modes.phrases();
        let selected = !pending && !stacking && self.typing_in(ctx).is_some_and(|i| !self.tabs[i].editor.sel.is_empty() || !self.tabs[i].editor.shadow.matches.is_empty());
        let nudges = stacking && h.stack.is_some() && prefs.nudge;
        let held = |on: bool, name: &str, low: &str| if !prefs.latches { format!("Hold: {low}") } else if on { format!("{name}: on") } else { name.to_string() };
        let lit = |on: bool| if on { CapState::Lit } else { CapState::Normal };
        let mut caps = vec![Cap::new(&hs[0].label, held(exact, "Letters", "letters")).state(lit(exact))];
        let formats = pending || stacking || selected;
        for (k, f) in FORMATS[..3].iter().enumerate() {
            let state = if h.applied.contains(&k) { CapState::Done } else if !formats && !h.over_text { CapState::Dim } else { CapState::Normal };
            caps.push(Cap { key: hs[k + 1].label.clone(), action: if formats { f.name } else { "Start" }.into(), state, tone: f.ink.filter(|_| formats), glyph: f.ink });
        }
        if pending && !prefs.chunk_key.is_empty() {
            caps.push(Cap::new(crate::keymap::display(&prefs.chunk_key), held(phrases, "Phrases", "phrases")).state(lit(phrases)));
        }
        let wheel = prefs.wheel != "off";
        let chip = match () {
            _ if pending && wheel => if exact { "Wheel: 1 letter" } else if phrases { "Wheel: 1 phrase" } else { "Wheel: 1 word" },
            _ if nudges && wheel => "Wheel: moves the end",
            _ => "",
        };
        let hint = if pending {
            if prefs.dwell { "Glide or roll to the last word, then press a format or rest there. Q or Esc drops the span." } else { "Glide or roll to the last word, then press a format. Q or Esc drops the span." }
        } else if stacking {
            if nudges && wheel { "Press another format to add it, or roll the wheel to move the end of these words." } else { "Press another format to add it to the same words." }
        } else if selected {
            "A format key applies to the selection."
        } else if h.over_text {
            "Press a key to start a span on this word."
        } else {
            "Point at text."
        };
        Model {
            title: "Hover select",
            close: "Turn hover select off",
            note: if self.typing_locked(&hs) { "Typing off" } else { "" },
            caps,
            chip,
            hint: hint.into(),
            ..Default::default()
        }
    }
}

/// Whether a format was put on (1) or taken off (-1).
pub fn direction(before: &[Para], after: &[Para], bit: u8) -> i32 {
    if bit == 0 { 0 } else { (pick::carrying(after, bit) as i64 - pick::carrying(before, bit) as i64).signum() as i32 }
}
