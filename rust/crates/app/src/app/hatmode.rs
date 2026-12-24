//! Hat mode (`hat-mode-ui.ts`): a letter over each word of the card the
//! cursor is in. Type one to pick the word, another for the end of a run,
//! then a format key. The letters move along the card as it is cut.

use std::collections::BTreeSet;

use cardmirror_core::pick::{self, Letters, Move, Phrases, Span, Wheel, WheelReader};
use cardmirror_core::{Pos, Selection};
use eframe::egui::{self, pos2, vec2, Color32, FontId, Key, Rect, Stroke, StrokeKind};

use super::modebar::{Cap, CapState, Model};
use super::modes::{apply_format, Armed, Bars, Press, FORMATS};
use super::App;
use crate::chrome::{self, Tokens};
use crate::editor::Editor;
use crate::keymap::{self, Action};

const HAT: f32 = 14.0;

#[derive(Clone, Copy, PartialEq, Debug)]
enum Phase {
    /// Nothing picked.
    Window,
    Span,
    /// Just formatted: another format goes on the same words.
    Committed,
    /// Marking letters inside a word.
    Letters,
}

#[derive(Clone, Debug)]
struct State {
    /// The card's first paragraph.
    card: usize,
    /// The first labelled word.
    start: Pos,
    phase: Phase,
    first: Option<Span>,
    far: Option<Span>,
    last: Option<(Pos, Pos)>,
    letters: Letters,
    done: bool,
    last_format: Option<(Pos, Pos)>,
    applied: BTreeSet<usize>,
}

pub struct Hat {
    pub editor: egui::Id,
    s: State,
    /// The state before each format, and how deep the history was then.
    undo: Vec<(usize, State)>,
    stamp: (u64, u64),
    texts: Vec<String>,
    /// Where the cursor was left: anything else means someone moved it.
    sel: Selection,
    words: Option<((u64, u64), usize, Phrases)>,
    reader: WheelReader,
    wheel_at: f64,
    repeat_at: f64,
    /// Bring the labels to their place in the pane once they are laid out.
    settle: u8,
    /// The labels drawn, and when they last moved.
    shown: Option<(usize, Pos)>,
    moved: f64,
    rail: Option<(f32, f32)>,
}

impl State {
    fn at(card: usize, start: Pos) -> State {
        State { card, start, phase: Phase::Window, first: None, far: None, last: None, letters: Letters::default(), done: false, last_format: None, applied: BTreeSet::new() }
    }

    fn drop_span(&mut self) {
        self.phase = Phase::Window;
        (self.first, self.far, self.last) = (None, None, None);
        (self.letters, self.done) = (Letters::default(), false);
    }

    fn marking(&self) -> bool {
        self.phase == Phase::Letters && !self.done
    }

    fn span(&self) -> Option<(Pos, Pos)> {
        let (a, b) = (self.first?, self.far?);
        Some((a.from.min(b.from), a.to.max(b.to)))
    }

    /// Everything moved with the text; false when the card is gone.
    fn remap(&mut self, to: &dyn Fn(Pos) -> Option<Pos>) -> bool {
        let Some(card) = to(Pos::new(self.card, 0)) else { return false };
        self.card = card.para;
        self.start = to(self.start).unwrap_or(card);
        let word = |w: Span| Some(Span { from: to(w.from)?, to: to(w.to)? }).filter(|w| w.from < w.to);
        let pair = |r: (Pos, Pos)| Some((to(r.0)?, to(r.1)?)).filter(|r| r.0 < r.1);
        self.last_format = self.last_format.and_then(pair);
        let (first, far, last) = (self.first.and_then(word), self.far.and_then(word), self.last.and_then(pair));
        let len = |w: Option<Span>| w.map(|w| w.to.offset.wrapping_sub(w.from.offset));
        let edited = len(first) != len(self.first);
        if (self.first.is_some() && first.is_none()) || (self.far.is_some() && far.is_none()) || (self.last.is_some() && last.is_none()) {
            self.drop_span();
            return true;
        }
        (self.first, self.far, self.last) = (first, far, last);
        if edited && self.phase == Phase::Letters {
            (self.phase, self.letters, self.done) = (Phase::Span, Letters::default(), false);
        }
        true
    }
}

/// The labels showing: the first one's word, and each letter with its word.
struct Hats {
    start: usize,
    letters: usize,
    all: Vec<(char, Span)>,
}

impl App {
    pub(super) fn toggle_hat(&mut self, ctx: &egui::Context) {
        if self.modes.armed == Armed::Hat {
            self.disarm();
            return;
        }
        let Some(t) = self.tabs.get(self.active) else { return };
        let e = &t.editor;
        if e.locked() {
            return self.say("Hat mode works in a document you can edit.", ctx);
        }
        let caret = e.sel.from();
        let Some(card) = pick::hat_card(&e.doc, caret.para) else { return self.say("Put the cursor in a card first.", ctx) };
        if Phrases::new(pick::hat_blocks(&e.doc, card)).words.is_empty() {
            return self.say("This card has no body text to cut.", ctx);
        }
        self.disarm();
        self.paintbrush = None;
        let e = &mut self.tabs[self.active].editor;
        e.request_focus = true;
        self.modes.hat = Some(Box::new(Hat {
            editor: e.id,
            s: State::at(card, caret),
            undo: Vec::new(),
            stamp: e.pick_stamp(),
            texts: e.doc.paras.iter().map(|p| p.text()).collect(),
            sel: e.sel,
            words: None,
            reader: WheelReader::default(),
            wheel_at: 0.0,
            repeat_at: 0.0,
            settle: 0,
            shown: None,
            moved: 0.0,
            rail: None,
        }));
        self.modes.armed = Armed::Hat;
        self.modes.win = self.win_id;
        self.hat_card(self.active, card, caret, false);
        self.modes.bar.spoken = "Hat mode on. Type a letter to pick a word.".into();
        ctx.request_repaint();
    }

    pub(super) fn hat_leave(&mut self) {
        let Some(h) = self.modes.hat.take() else { return };
        for t in self.tabs.iter_mut().chain(self.others.iter_mut().flat_map(|w| w.tabs.iter_mut())).filter(|t| t.editor.id == h.editor) {
            let e = &mut t.editor;
            e.pick_hold_still(h.s.first.map_or(h.s.start, |f| f.from), &self.settings.display);
            e.hat_paras.clear();
            e.picking = false;
        }
        self.modes.bar.spoken = "Hat mode off".into();
    }

    /// The card's words, kept until the document changes.
    fn hat_words(&mut self, i: usize, card: usize) -> &Phrases {
        let e = &self.tabs[i].editor;
        let key = e.pick_stamp();
        let h = self.modes.hat.as_mut().unwrap();
        if !h.words.as_ref().is_some_and(|w| w.0 == key && w.1 == card) {
            h.words = Some((key, card, Phrases::new(pick::hat_blocks(&e.doc, card))));
        }
        &h.words.as_ref().unwrap().2
    }

    fn hats(&mut self, i: usize) -> Hats {
        let p = &self.settings.prefs.modes;
        let trim = p.hat_trim;
        // Letters that are commands by themselves are left out.
        let taken: Vec<char> = keymap::bindings(&self.settings.key_overrides, &[])
            .keys()
            .filter(|c| !(c.cmd || c.ctrl || c.alt || c.shift))
            .filter_map(|c| letter(c.key))
            .collect();
        let letters = pick::hat_letters(p.hat_order == "alphabetical", &taken);
        let (card, at) = {
            let s = &self.modes.hat.as_ref().unwrap().s;
            (s.card, s.start)
        };
        let w = self.hat_words(i, card);
        if w.words.is_empty() {
            return Hats { start: 0, letters: letters.len(), all: Vec::new() };
        }
        let start = pick::word_index(&w.words, at);
        let n = pick::window_count(w, start, letters.len(), trim);
        let all = letters.iter().copied().zip(w.words[start..].iter().copied()).take(n).collect();
        Hats { start, letters: letters.len(), all }
    }

    /// Put the labels on a card, from the word at `near`.
    fn hat_card(&mut self, i: usize, card: usize, near: Pos, caret: bool) {
        let w = self.hat_words(i, card);
        let Some(first) = w.words.first().copied() else { return };
        let inside = w.blocks.iter().any(|b| b.para == near.para);
        let start = if inside { w.words[pick::word_index(&w.words, near)].from } else { first.from };
        let paras: Vec<usize> = w.blocks.iter().map(|b| b.para).collect();
        let e = &mut self.tabs[i].editor;
        e.pick_hold_still(start, &self.settings.display);
        e.hat_paras = paras;
        e.picking = false;
        if caret {
            e.sel = Selection::caret(start);
        }
        let sel = e.sel;
        let h = self.modes.hat.as_mut().unwrap();
        h.s = State { last_format: h.s.last_format, ..State::at(card, start) };
        h.sel = sel;
        h.settle = 2;
    }

    /// The labels start at `at` now.
    fn hat_window(&mut self, at: Pos) {
        let h = self.modes.hat.as_mut().unwrap();
        h.s.start = at;
        h.settle = h.settle.max(1);
    }

    fn hat_refuse(&mut self, why: &str, now: f64) {
        self.modes.bar.refuse(now);
        if !why.is_empty() {
            self.modes.bar.flash(why, now);
        }
    }

    /// A key while hat mode is on. True: it was for the mode.
    pub(super) fn hat_key(&mut self, p: Press, now: f64, _ctx: &egui::Context) -> bool {
        let Some(h) = &self.modes.hat else { return false };
        let Some(i) = self.tab_of(Some(h.editor)) else { return false };
        let s = &h.s;
        let tally = self.settings.prefs.modes.tally;
        let nothing = s.phase == Phase::Window || (s.phase == Phase::Committed && s.last.is_none());
        // Your own format keys work here too.
        let combo = keymap::combo_of(p.key, p.mods);
        let bound = match keymap::bindings(&self.settings.key_overrides, &self.settings.keyboard_macros).get(&combo) {
            Some(Action::Command(id)) => FORMATS.iter().position(|f| f.id == *id),
            _ => None,
        };
        let own = if p.chorded() || p.mods.shift {
            None
        } else {
            match p.key {
                Key::Space => Some(3),
                Key::Semicolon => Some(2),
                Key::K if !s.marking() => Some(0),
                Key::L if !s.marking() => Some(1),
                _ => None,
            }
        };
        if let Some(f) = bound.or(own) {
            if nothing && bound.is_some() {
                return false;
            }
            if !p.repeat {
                self.modes.count_key(tally, true);
                self.press_format(f, now);
                if nothing {
                    self.hat_refuse("Pick a word first: type the letter over it.", now);
                } else {
                    self.hat_format(i, f, now);
                }
            }
            return true;
        }
        if p.chorded() {
            return false;
        }
        match p.key {
            Key::Escape => self.hat_escape(i, now),
            Key::Backspace | Key::Delete => self.hat_backspace(i, now),
            Key::Enter if p.repeat => {}
            Key::Enter => self.hat_enter(now),
            Key::ArrowDown => self.hat_move(i, Move::NextParagraph, false, now),
            Key::ArrowUp => self.hat_move(i, Move::PrevParagraph, false, now),
            Key::Home => self.hat_move(i, Move::Home, false, now),
            Key::Comma => self.hat_move(i, Move::Prev, false, now),
            Key::Period => self.hat_move(i, Move::Next, false, now),
            Key::Quote => self.modes.hat.as_mut().unwrap().settle = 1,
            Key::Slash => self.hat_to_view(i, now),
            Key::Tab => return false,
            k => {
                let name = k.symbol_or_name();
                if name.chars().count() != 1 || matches!(k, Key::ArrowLeft | Key::ArrowRight) {
                    return false;
                }
                self.hat_char(i, letter(k).or_else(|| letter(p.place)), p, tally, now);
            }
        }
        true
    }

    fn press_format(&mut self, f: usize, now: f64) {
        let at = match self.modes.hat.as_ref().unwrap().s.phase {
            Phase::Span => 2,
            Phase::Letters => if self.modes.hat.as_ref().unwrap().s.done { 0 } else { 2 },
            _ => 3,
        };
        self.modes.bar.press(at + f, now);
    }

    fn hat_char(&mut self, i: usize, c: Option<char>, p: Press, tally: bool, now: f64) {
        let h = self.modes.hat.as_mut().unwrap();
        let (phase, marking) = (h.s.phase, h.s.marking());
        if phase != Phase::Letters && matches!(c, Some('i' | 'o')) {
            if p.repeat && now - h.repeat_at < 0.09 {
                return;
            }
            h.repeat_at = now;
            if !p.repeat {
                self.modes.count_key(tally, true);
            }
            let mv = match (c == Some('o'), p.mods.shift) {
                (true, true) => Move::NextParagraph,
                (false, true) => Move::PrevParagraph,
                (true, false) => Move::Next,
                (false, false) => Move::Prev,
            };
            return self.hat_move(i, mv, p.repeat, now);
        }
        if p.repeat {
            return;
        }
        self.modes.count_key(tally, true);
        let Some(c) = c else { return self.hat_refuse("", now) };
        if !marking {
            if c == 'q' {
                return self.hat_escape(i, now);
            }
            if phase == Phase::Letters {
                return self.hat_refuse("The letters are marked: press a format, or Backspace to mark more.", now);
            }
            if c == 'p' {
                return self.hat_to_last(i, now);
            }
        }
        if phase == Phase::Letters {
            let h = self.modes.hat.as_mut().unwrap();
            let w = h.s.first.unwrap();
            let word: Vec<char> = self.tabs[i].editor.doc.paras[w.from.para].text().chars().skip(w.from.offset).take(w.to.offset - w.from.offset).collect();
            match h.s.letters.mark(&word, c, p.mods.shift) {
                Some(n) => h.s.letters = n,
                None => self.hat_refuse("", now),
            }
            return;
        }
        let word = self.hats(i).all.into_iter().find(|h| h.0 == c).map(|h| h.1);
        let Some(word) = word else { return self.hat_refuse("", now) };
        let h = self.modes.hat.as_mut().unwrap();
        let first = h.s.first.filter(|_| phase == Phase::Span).unwrap_or(word);
        h.s.drop_span();
        h.s.applied.clear();
        (h.s.phase, h.s.first, h.s.far) = (Phase::Span, Some(first), Some(word));
        let n = {
            let span = h.s.span().unwrap();
            pick::count_words(&self.tabs[i].editor.doc, span.0, span.1)
        };
        let sel = if word.from >= first.from { Selection { anchor: first.from, head: word.to } } else { Selection { anchor: first.to, head: word.from } };
        self.hat_select(i, sel, true);
        self.modes.bar.spoken = if n == 1 { "One word picked".into() } else { format!("{n} words picked") };
    }

    fn hat_select(&mut self, i: usize, sel: Selection, picking: bool) {
        let e = &mut self.tabs[i].editor;
        e.sel = sel;
        e.picking = picking;
        self.modes.hat.as_mut().unwrap().sel = sel;
    }

    fn hat_drop(&mut self, i: usize) {
        let h = self.modes.hat.as_mut().unwrap();
        let at = h.s.first.map_or(h.s.start, |f| f.from);
        h.s.drop_span();
        self.hat_select(i, Selection::caret(at), false);
    }

    fn hat_escape(&mut self, i: usize, now: f64) {
        let h = self.modes.hat.as_mut().unwrap();
        match h.s.phase {
            Phase::Letters => (h.s.phase, h.s.letters, h.s.done) = (Phase::Span, Letters::default(), false),
            Phase::Span => self.hat_drop(i),
            _ => self.hat_refuse("", now),
        }
    }

    fn hat_backspace(&mut self, i: usize, now: f64) {
        let h = self.modes.hat.as_mut().unwrap();
        match h.s.phase {
            Phase::Letters if h.s.done => h.s.done = false,
            Phase::Letters if h.s.letters.steps.is_empty() => (h.s.phase, h.s.letters) = (Phase::Span, Letters::default()),
            Phase::Letters => h.s.letters = h.s.letters.unmark(),
            Phase::Span => self.hat_drop(i),
            _ => self.hat_refuse("", now),
        }
    }

    /// Enter goes inside a picked word, and says its letters are marked.
    fn hat_enter(&mut self, now: f64) {
        let h = self.modes.hat.as_mut().unwrap();
        match h.s.phase {
            Phase::Letters if !h.s.done && !h.s.letters.steps.is_empty() => {
                h.s.done = true;
                self.modes.bar.spoken = "Letters marked. Press a format.".into();
            }
            Phase::Span if h.s.first == h.s.far => {
                (h.s.phase, h.s.letters, h.s.done) = (Phase::Letters, Letters::default(), false);
                self.modes.bar.spoken = "Inside the word. Type its letters to mark them, then Enter.".into();
            }
            _ => self.hat_refuse("", now),
        }
    }

    fn hat_move(&mut self, i: usize, mv: Move, quiet: bool, now: f64) {
        let s = &self.modes.hat.as_ref().unwrap().s;
        let (phase, card) = (s.phase, s.card);
        if phase == Phase::Letters {
            if !quiet {
                self.hat_refuse("", now);
            }
            return;
        }
        let trim = self.settings.prefs.modes.hat_trim;
        let hats = self.hats(i);
        let forward = matches!(mv, Move::Next | Move::NextParagraph);
        let home = matches!(mv, Move::Home);
        let w = self.hat_words(i, card);
        if let Some(to) = pick::move_window(w, hats.start, hats.all.len(), mv, hats.letters, trim) {
            let at = w.words[to].from;
            return self.hat_window(at);
        }
        // Past the card's edge: the card beside it.
        let beside = if home { None } else { neighbour(&self.tabs[i].editor, card, forward) };
        let Some((next, words)) = beside else {
            if !quiet {
                self.hat_refuse("", now);
                self.modes.bar.spoken = if forward { "End of the last card" } else { "Start of the first card" }.into();
            }
            return;
        };
        let at = if forward { words[0] } else { words[words.len().saturating_sub(hats.letters)] }.from;
        self.hat_card(i, next, at, true);
        self.modes.bar.spoken = if forward { "Next card" } else { "Previous card" }.into();
    }

    /// The labels go to the text a third of the way down the pane.
    fn hat_to_view(&mut self, i: usize, now: f64) {
        let e = &self.tabs[i].editor;
        let s = &self.modes.hat.as_ref().unwrap().s;
        let at = e.drawn.filter(|_| s.phase != Phase::Letters).and_then(|(v, _)| {
            let x = e.pick_card(&(s.card..s.card + 1))?.min.x + 80.0;
            Some(e.pos_at_screen(pos2(x, v.min.y + v.height() * 0.35), &self.settings.display))
        });
        let Some(at) = at else { return self.hat_refuse("", now) };
        let was = s.card;
        let card = pick::hat_card(&e.doc, at.para).filter(|c| !Phrases::new(pick::hat_blocks(&e.doc, *c)).words.is_empty());
        let Some(card) = card else { return self.hat_refuse("No card on that line.", now) };
        if card != was {
            return self.hat_card(i, card, at, true);
        }
        let w = self.hat_words(i, card);
        let to = w.words[pick::word_index(&w.words, at)].from;
        self.hat_window(to);
    }

    /// P: back to where you last formatted something.
    fn hat_to_last(&mut self, i: usize, now: f64) {
        let s = &self.modes.hat.as_ref().unwrap().s;
        let (card, last) = (s.card, s.last_format);
        if let Some((at, _)) = last {
            if let Some(c) = pick::hat_card(&self.tabs[i].editor.doc, at.para).filter(|c| *c != card) {
                return self.hat_card(i, c, at, true);
            }
        }
        let w = self.hat_words(i, card);
        let to = match last {
            Some((at, _)) => Some(w.words[pick::word_index(&w.words, at)].from),
            None => last_formatted(w),
        };
        match to {
            Some(to) => self.hat_window(to),
            None => self.hat_refuse("Nothing in this card is formatted yet.", now),
        }
    }

    fn hat_format(&mut self, i: usize, k: usize, now: f64) {
        let f = &FORMATS[k];
        let strip = self.settings.strip_highlight_on_clear;
        let s = self.modes.hat.as_ref().unwrap().s.clone();
        let next = |app: &mut App, end: Pos| {
            if !app.settings.prefs.modes.hat_advance {
                return s.start;
            }
            app.hat_words(i, s.card).words.iter().find(|w| w.from >= end).map_or(s.start, |w| w.from)
        };
        let (runs, start) = match s.phase {
            Phase::Span => {
                let span = s.span().unwrap();
                (vec![span], next(self, span.1))
            }
            Phase::Letters => {
                let w = s.first.unwrap();
                let at = |o: usize| Pos::new(w.from.para, w.from.offset + o);
                let mut r: Vec<_> = s.letters.runs().into_iter().map(|(a, b)| (at(a), at(b))).collect();
                if r.is_empty() {
                    r.push((w.from, w.to));
                }
                (r, next(self, w.to))
            }
            _ => (vec![s.last.unwrap()], s.start),
        };
        let again = s.phase == Phase::Committed;
        let e = &mut self.tabs[i].editor;
        let (depth, keep) = (e.undo_depth(), e.sel);
        let Some(before) = apply_format(e, f, &runs, strip) else {
            e.sel = keep;
            let stamp = e.pick_stamp();
            self.modes.hat.as_mut().unwrap().stamp = stamp;
            let why = self.refusal(f);
            return self.hat_refuse(why, now);
        };
        let depth = depth.min(e.undo_depth() - 1);
        // Letters report on their whole word.
        let span = if s.phase == Phase::Letters { s.first.map(|w| (w.from, w.to)).unwrap() } else { runs[0] };
        let caret = if runs.len() > 1 { span.1 } else { runs[0].1 };
        let (text, words, _) = self.format_report(i, &before, span, f, again, now);
        self.modes.bar.spoken = if s.phase == Phase::Letters { format!("{} part of a word", f.past) } else { text };
        if !again {
            self.count_span(i, true, if s.phase == Phase::Letters { 1 } else { words }, now);
        }
        self.hat_select(i, Selection::caret(caret), false);
        let stamp = self.tabs[i].editor.pick_stamp();
        let h = self.modes.hat.as_mut().unwrap();
        h.stamp = stamp;
        h.undo.retain(|u| u.0 < depth);
        h.undo.push((depth, s.clone()));
        if h.undo.len() > 20 {
            h.undo.remove(0);
        }
        h.s.drop_span();
        if runs.len() == 1 {
            (h.s.phase, h.s.last, h.s.last_format) = (Phase::Committed, Some(runs[0]), Some(runs[0]));
        }
        if !again {
            h.s.applied.clear();
        }
        h.s.applied.insert(k);
        if !again {
            self.hat_window(start);
        }
    }

    pub(super) fn hat_wheel(&mut self, w: Wheel, now: f64) -> bool {
        let p = &self.settings.prefs.modes;
        let (step, tally) = (p.wheel_step, p.tally);
        if p.hat_wheel != "window" {
            return false;
        }
        let over = self.modes.over;
        let Some(h) = self.modes.hat.as_mut().filter(|h| over == Some(h.editor)) else { return false };
        let Some(steps) = h.reader.read(w, "on", step) else { return false };
        if steps == 0 || now - h.wheel_at < 0.07 {
            return true;
        }
        h.wheel_at = now;
        let Some(i) = self.tab_of(over) else { return false };
        self.modes.count_notches(tally, true, 1);
        self.hat_move(i, if steps > 0 { Move::Next } else { Move::Prev }, false, now);
        true
    }

    /// Catch up with changes made by someone or something else. False when
    /// there is no card to label any more.
    fn hat_sync(&mut self, i: usize) -> bool {
        let e = &mut self.tabs[i].editor;
        if e.locked() {
            return false;
        }
        let stamp = e.pick_stamp();
        let h = self.modes.hat.as_mut().unwrap();
        if stamp != h.stamp {
            h.stamp = stamp;
            let depth = e.undo_depth();
            if let Some(k) = h.undo.iter().position(|u| u.0 == depth).filter(|_| e.can_redo()) {
                // A format was undone: back to how things were when it was applied.
                h.s = h.undo[k].1.clone();
                h.undo.truncate(k);
                h.settle = 1;
                let sel = match (h.s.phase, h.s.first, h.s.far) {
                    (Phase::Span | Phase::Letters, Some(a), Some(b)) => if b.from >= a.from { Selection { anchor: a.from, head: b.to } } else { Selection { anchor: a.to, head: b.from } },
                    _ => e.sel,
                };
                let picking = matches!(h.s.phase, Phase::Span | Phase::Letters);
                self.hat_select(i, sel, picking);
                return true;
            }
            let texts: Vec<String> = e.doc.paras.iter().map(|p| p.text()).collect();
            if texts != h.texts {
                let to = |p: Pos| pick::moved(&h.texts, &e.doc.paras, p);
                if !h.s.remap(&to) {
                    return false;
                }
                h.undo.clear();
                h.texts = texts;
                let blocks = pick::hat_blocks(&e.doc, h.s.card);
                e.hat_paras = blocks.iter().map(|b| b.para).collect();
                if let (Phase::Span | Phase::Letters, Some((a, b))) = (h.s.phase, h.s.span()) {
                    e.sel = Selection { anchor: a, head: b };
                } else {
                    e.picking = false;
                }
                h.sel = e.sel;
                return pick::hat_card(&e.doc, h.s.card).is_some() && !Phrases::new(blocks).words.is_empty();
            }
        }
        if e.sel != h.sel {
            // The cursor was put somewhere else.
            h.sel = e.sel;
            e.picking = false;
            h.s.drop_span();
            let at = e.sel.from();
            let card = pick::hat_card(&e.doc, at.para).filter(|c| *c != h.s.card && !Phrases::new(pick::hat_blocks(&e.doc, *c)).words.is_empty());
            if let Some(c) = card {
                self.hat_card(i, c, at, false);
            }
        }
        true
    }

    pub(super) fn hat_frame(&mut self, ctx: &egui::Context, t: &Tokens, still: bool, now: f64) -> (Option<usize>, Model) {
        let i = self.modes.hat.as_ref().and_then(|h| self.tab_of(Some(h.editor)));
        let Some(i) = i.filter(|i| self.hat_sync(*i)) else {
            self.disarm();
            return (None, Model::default());
        };
        let view = self.tabs[i].editor.pick_view(ctx);
        let model = self.hat_model();
        let Some(view) = view else { return (Some(i), model) };
        let hats = self.hats(i);
        // Bring the labels to their place in the pane.
        let gliding = self.modes.gliding(self.tabs[i].editor.id);
        let h = self.modes.hat.as_mut().unwrap();
        if h.settle > 0 {
            h.settle -= 1;
            ctx.request_repaint();
            if h.settle == 0 {
                let e = &mut self.tabs[i].editor;
                if let Some(r) = hats.all.first().and_then(|h| e.pick_letter(h.1.from, &self.settings.display)) {
                    let dy = r.min.y - (view.min.y + view.height() * 0.35);
                    if dy.abs() >= 1.0 || gliding {
                        self.modes.glide_by(e, dy, still, now);
                    }
                }
            }
        }
        let e = &self.tabs[i].editor;
        let d = &self.settings.display;
        let h = self.modes.hat.as_mut().unwrap();
        let p = ctx.layer_painter(egui::LayerId::background()).with_clip_rect(view);
        let ring = t.accent.gamma_multiply(0.7);
        // The card being cut.
        let last = e.hat_paras.last().map_or(h.s.card, |k| *k);
        if let Some(r) = e.pick_card(&(h.s.card..last + 1)) {
            p.rect_stroke(r.expand(6.0), 6.0, Stroke::new(2.0_f32, ring), StrokeKind::Outside);
        }
        let mut busy = false;
        if h.shown != Some((h.s.card, h.s.start)) {
            h.shown = Some((h.s.card, h.s.start));
            h.moved = now;
        }
        let bars: &mut Bars = &mut self.modes.bars;
        match (h.s.phase, h.s.first, h.s.far) {
            (Phase::Span, Some(a), Some(b)) => {
                let boxes = e.pick_rects(a.from.min(b.from), a.to.max(b.to), d);
                busy |= bars.paint(&p, t, boxes, b.from >= a.from, still, now);
            }
            _ => bars.clear(),
        }
        if h.s.phase == Phase::Letters {
            let w = h.s.first.unwrap();
            for r in e.pick_rects(w.from, w.to, d) {
                p.rect(r.expand2(vec2(3.0, 2.0)), 5.0, t.accent.gamma_multiply(0.12), Stroke::new(1.5_f32, ring), StrokeKind::Inside);
            }
            let at = |o: usize| Pos::new(w.from.para, w.from.offset + o);
            for (a, b) in h.s.letters.runs() {
                for r in e.pick_rects(at(a), at(b), d) {
                    p.rect_filled(r, 2.0, t.accent.gamma_multiply(0.26));
                    p.rect_filled(r.with_min_y(r.max.y - 2.0), 0.0, t.accent);
                }
            }
            if let Some((which, _)) = &h.s.letters.tie {
                for (n, o) in which.iter().take(9).enumerate() {
                    if let Some(r) = e.pick_letter(at(*o), d) {
                        let to = Rect::from_center_size(pos2(r.center().x, r.min.y - HAT / 2.0 + 1.0), vec2(HAT, HAT));
                        label(&p, to, &(n + 1).to_string(), t.accent, t.on_accent, HAT / 2.0, 1.0);
                    }
                }
            }
            h.rail = None;
        } else {
            let rects: Vec<Option<Rect>> = hats.all.iter().map(|h| e.pick_letter(h.1.from, d)).collect();
            let tops = row_tops(&rects);
            let mut prev: Option<Rect> = None;
            let mut block = Rect::NOTHING;
            for (k, ((c, w), r)) in hats.all.iter().zip(&rects).enumerate() {
                let Some(r) = r else { continue };
                block = block.union(*r);
                let mut to = Rect::from_min_size(pos2(r.min.x - 1.0, tops[k] - HAT), vec2(HAT, HAT));
                if let Some(q) = prev.filter(|q| (q.min.y - to.min.y).abs() < HAT / 2.0 && to.min.x < q.max.x + 1.0) {
                    to = to.translate(vec2(q.max.x + 1.0 - to.min.x, 0.0));
                }
                prev = Some(to);
                let picked = h.s.phase == Phase::Span && (h.s.first == Some(*w) || h.s.far == Some(*w));
                let (bg, fg) = if picked { (t.accent, t.on_accent) } else { (t.text, t.bg) };
                let wait = (k as f64 * 0.005).min(0.11);
                let q = if still { 1.0 } else { ((now - h.moved - wait) / 0.13).clamp(0.0, 1.0) as f32 };
                busy |= q < 1.0;
                let q = 1.0 - (1.0 - q).powi(3);
                let to = Rect::from_center_size(to.center() + vec2(0.0, 4.0 * (1.0 - q)), to.size() * (0.7 + 0.3 * q));
                label(&p, to, &c.to_uppercase().to_string(), bg, fg, HAT * 0.28, q);
            }
            if block.is_positive() {
                // The rail beside the labelled lines slides after them.
                let (top, end) = (block.min.y - e.draw_y(), block.max.y - e.draw_y());
                let (a, b) = h.rail.filter(|_| !still).unwrap_or((top, end));
                let k = 1.0 - (-(ctx.input(|i| i.stable_dt)) / 0.045).exp();
                let go = |x: f32, y: f32| if (x - y).abs() < 0.5 { y } else { x + (y - x) * k };
                let (a, b) = (go(a, top), go(b, end));
                busy |= (a, b) != (top, end);
                h.rail = Some((a, b));
                let x = block.min.x - 12.0;
                p.rect_filled(Rect::from_min_max(pos2(x, a + e.draw_y()), pos2(x + 3.0, b + e.draw_y())), 2.0, ring);
            }
        }
        if busy {
            ctx.request_repaint();
        }
        (Some(i), model)
    }

    fn hat_model(&self) -> Model {
        let s = &self.modes.hat.as_ref().unwrap().s;
        let marking = s.marking();
        let ready = s.phase == Phase::Span || (s.phase == Phase::Letters && !marking);
        let again = s.phase == Phase::Committed && s.last.is_some();
        let dim = |on: bool| if on { CapState::Normal } else { CapState::Dim };
        let formats = FORMATS.iter().enumerate().map(|(k, f)| {
            let off = marking && k < 2;
            Cap {
                key: if off { "\u{2014}" } else { f.key }.into(),
                action: f.name.into(),
                state: if again && s.applied.contains(&k) { CapState::Done } else { dim(ready || again || (marking && k >= 2)) },
                tone: f.ink.filter(|i| *i != super::modebar::Ink::Highlight || ready || again),
                glyph: f.ink.filter(|_| !off),
            }
        });
        let one = s.phase == Phase::Span && s.first == s.far;
        let (caps, hint): (Vec<Cap>, &str) = match s.phase {
            Phase::Letters if marking => {
                let tie = s.letters.tie.as_ref().map(|t| t.0.len().min(9));
                let mut c = vec![
                    Cap::new("a\u{2013}z", "Mark a letter"),
                    Cap::new("\u{21e7} a\u{2013}z", "Through it"),
                    Cap::new(format!("1\u{2013}{}", tie.unwrap_or(9)), "Which one").state(if tie.is_some() { CapState::Lit } else { CapState::Dim }),
                    Cap::new("Enter", "Done").state(dim(!s.letters.steps.is_empty())),
                ];
                c.extend(formats.skip(2));
                (c, if tie.is_some() { "That letter appears more than once: a digit picks which, any other key keeps the first." } else { "Type the letters to mark, then Enter. Backspace unmarks, Esc goes back to the whole word." })
            }
            Phase::Letters => (formats.chain([Cap::new("\u{232b}", "Mark more")]).collect(), "Press a format for the marked letters. Backspace goes back to marking, Q to the whole word."),
            Phase::Span => {
                let mut c = vec![Cap::new("A\u{2013}Z", if one { "End of a run" } else { "Move the end" }), Cap::new("Enter", "Inside the word").state(dim(one))];
                c.extend(formats);
                c.push(Cap::new("Q", "Drop"));
                (c, if one { "K, L or ; formats this word and Space clears it. Another letter makes it a run." } else { "K, L or ; formats the run and Space clears it. Another letter moves its end." })
            }
            _ => {
                let mut c = vec![Cap::new("A\u{2013}Z", "Pick a word"), Cap::new("I  O", "Move labels"), Cap::new("\u{21e7} I  O", "By paragraph")];
                c.extend(formats);
                let hint = if again {
                    "Press another format to add it to the same words, or a letter for the next span."
                } else if self.settings.prefs.modes.hat_wheel == "window" {
                    "Type the letter over a word to pick it. The wheel, or I and O, moves the labels; P goes back to your last format."
                } else {
                    "Type the letter over a word to pick it. I and O move the labels; ' shows them, / puts them here, P goes to your last format."
                };
                (c, hint)
            }
        };
        Model { title: "Hat mode", close: "Leave hat mode", note: "Typing off", caps, hint: hint.into(), ..Default::default() }
    }
}

/// The letter or digit a key types.
fn letter(k: Key) -> Option<char> {
    let mut c = k.symbol_or_name().chars();
    let l = c.next().filter(|_| c.next().is_none())?;
    l.is_ascii_alphanumeric().then(|| l.to_ascii_lowercase())
}

/// The next card with words to label, and its words.
fn neighbour(e: &Editor, card: usize, forward: bool) -> Option<(usize, Vec<Span>)> {
    let n = e.doc.paras.len();
    let try_at = |k: usize| {
        (pick::hat_card(&e.doc, k) == Some(k)).then(|| Phrases::new(pick::hat_blocks(&e.doc, k)).words).filter(|w| !w.is_empty()).map(|w| (k, w))
    };
    if forward { (card + 1..n).find_map(try_at) } else { (0..card).rev().find_map(try_at) }
}

/// Where the last formatted run of a card starts.
fn last_formatted(p: &Phrases) -> Option<Pos> {
    let has = |w: &Span| p.blocks.iter().find(|b| b.para == w.from.para).is_some_and(|b| b.fmt[w.from.offset..w.to.offset].iter().any(|f| *f != 0));
    let end = p.words.iter().rposition(has)?;
    let same = |k: &usize| p.words[*k].from.para == p.words[end].from.para && has(&p.words[*k]);
    let first = (0..=end).rev().take_while(same).last()?;
    Some(p.words[first].from)
}

/// Labels on one line share its top.
fn row_tops(rects: &[Option<Rect>]) -> Vec<f32> {
    let mut tops = vec![0.0; rects.len()];
    let (mut start, mut bottom, mut left) = (0, f32::MIN, f32::MIN);
    let mut close = |from: usize, to: usize| {
        let t = rects[from..to].iter().flatten().map(|r| r.min.y).fold(f32::INFINITY, f32::min);
        tops[from..to].fill(t);
    };
    for (k, r) in rects.iter().enumerate() {
        let Some(r) = r else { continue };
        if r.min.x < left || r.min.y >= bottom {
            close(start, k);
            (start, bottom) = (k, r.max.y);
        } else {
            bottom = bottom.max(r.max.y);
        }
        left = r.min.x;
    }
    close(start, rects.len());
    tops
}

fn label(p: &egui::Painter, r: Rect, text: &str, bg: Color32, fg: Color32, radius: f32, a: f32) {
    p.add(egui::Shadow { offset: [0, 1], blur: 2, spread: 0, color: Color32::from_black_alpha((64.0 * a) as u8) }.as_shape(r, radius));
    p.rect_filled(r, radius, bg.gamma_multiply(a));
    p.text(r.center(), egui::Align2::CENTER_CENTER, text, FontId::new(10.5 * r.height() / HAT, chrome::bold_family()), fg.gamma_multiply(a));
}
