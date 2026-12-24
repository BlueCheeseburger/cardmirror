//! Selecting without dragging: what hover select and hat mode have in common
//! and their own rules (`text-units.ts`, `hover-select-core.ts`,
//! `hat-mode-core.ts`), apart from anything on screen.

use crate::edit::Pos;
use crate::model::{Doc, Evidence, Kind, Para};
use crate::motion::{class, Class};
use std::collections::BTreeSet;

pub const UNDERLINE: u8 = 1;
pub const EMPHASIS: u8 = 2;
pub const HIGHLIGHT: u8 = 4;

/// One paragraph's letters, and each one's formatting bits.
pub struct Block {
    pub para: usize,
    pub text: Vec<char>,
    pub fmt: Vec<u8>,
}

impl Block {
    pub fn of(doc: &Doc, para: usize) -> Block {
        Block::from_para(&doc.paras[para], para)
    }

    pub fn from_para(p: &Para, para: usize) -> Block {
        let (mut text, mut fmt) = (Vec::new(), Vec::new());
        for r in &p.runs {
            let m = &r.marks;
            let bits = if m.underline_direct || m.evidence == Some(Evidence::Underline) { UNDERLINE } else { 0 } | if m.evidence == Some(Evidence::Emphasis) { EMPHASIS } else { 0 } | if m.highlight.is_some() { HIGHLIGHT } else { 0 };
            let at = text.len();
            text.extend(r.text.chars());
            fmt.extend(std::iter::repeat_n(bits, text.len() - at));
        }
        Block { para, text, fmt }
    }

    fn word(&self, i: usize) -> bool {
        class(self.text[i]) == Class::Word
    }
}

/// A run of letters, of spaces or of punctuation in one paragraph.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Span {
    pub from: Pos,
    pub to: Pos,
}

/// The unit holding the letter after `p` (the last one at a paragraph's end):
/// its span, and whether it is only a gap. With `absorb` a word takes the
/// spaces after it.
pub fn unit_at(doc: &Doc, p: Pos, absorb: bool) -> Option<(Span, bool)> {
    let b = Block::of(doc, p.para);
    let i = p.offset.min(b.text.len().checked_sub(1)?);
    let c = class(b.text[i]);
    let span = |lo, hi| Span { from: Pos::new(p.para, lo), to: Pos::new(p.para, hi) };
    if c == Class::Tab {
        return Some((span(i, i + 1), true));
    }
    let (mut lo, mut hi) = (i, i + 1);
    while lo > 0 && class(b.text[lo - 1]) == c {
        lo -= 1;
    }
    while hi < b.text.len() && class(b.text[hi]) == c {
        hi += 1;
    }
    if absorb && c != Class::Space {
        while hi < b.text.len() && class(b.text[hi]) == Class::Space {
            hi += 1;
        }
    }
    Some((span(lo, hi), c == Class::Space))
}

/// What pointing at `p` means: a gap stands for the word beside it.
pub fn pointed(doc: &Doc, p: Pos) -> Option<(Span, bool)> {
    let u = unit_at(doc, p, false)?;
    if !u.1 {
        return Some(u);
    }
    let before = || (u.0.from.offset > 0).then(|| unit_at(doc, Pos::new(p.para, u.0.from.offset - 1), false)).flatten();
    if p <= u.0.from && u.0.from.offset > 0 {
        return before();
    }
    if u.0.to.offset < doc.paras[p.para].len() {
        return unit_at(doc, u.0.to, false);
    }
    before().or(Some(u))
}

/// The paragraphs a span started at `para` can reach: its card's (tables
/// aside), or that paragraph alone.
pub fn reach(doc: &Doc, para: usize) -> Vec<Block> {
    let head = (0..=para).rev().find(|&k| doc.paras[k].kind == Kind::Tag || matches!(doc.paras[k].kind, Kind::Pocket | Kind::Hat | Kind::Block | Kind::Analytic));
    let range = match head.filter(|&h| doc.paras[h].kind == Kind::Tag) {
        Some(h) if doc.card_range(h).contains(&para) => doc.card_range(h),
        _ => para..para + 1,
    };
    range.filter(|&k| doc.paras[k].kind != Kind::Raw).map(|k| Block::of(doc, k)).collect()
}

/// Every word, in order.
pub fn words(blocks: &[Block]) -> Vec<Span> {
    let mut out = Vec::new();
    for b in blocks {
        let mut i = 0;
        while i < b.text.len() {
            if !b.word(i) {
                i += 1;
                continue;
            }
            let from = i;
            while i < b.text.len() && b.word(i) {
                i += 1;
            }
            out.push(Span { from: Pos::new(b.para, from), to: Pos::new(b.para, i) });
        }
    }
    out
}

pub fn count_words(doc: &Doc, from: Pos, to: Pos) -> usize {
    if from >= to {
        return 0;
    }
    (from.para..=to.para)
        .map(|k| {
            let mut b = Block::of(doc, k);
            b.text.truncate(if k == to.para { to.offset } else { usize::MAX });
            b.text.drain(..if k == from.para { from.offset.min(b.text.len()) } else { 0 });
            words(&[b]).len()
        })
        .sum()
}

/// Words in the span, and how many of them carry `bit`.
pub fn words_carrying(doc: &Doc, from: Pos, to: Pos, bit: u8) -> (usize, usize) {
    let (mut total, mut has) = (0, 0);
    for k in from.para..=to.para {
        let b = Block::of(doc, k);
        let lo = if k == from.para { from.offset } else { 0 };
        let hi = if k == to.para { to.offset } else { usize::MAX };
        for w in words(std::slice::from_ref(&b)) {
            let (a, z) = (w.from.offset.max(lo), w.to.offset.min(hi));
            if a < z {
                total += 1;
                has += usize::from(b.fmt[a..z].iter().any(|f| f & bit != 0));
            }
        }
    }
    (total, has)
}

/// Letters carrying `bit` in these paragraphs.
pub fn carrying(paras: &[Para], bit: u8) -> usize {
    paras.iter().map(|p| Block::from_para(p, 0).fmt.iter().filter(|f| **f & bit != 0).count()).sum()
}

/// The letters whose formatting differs between two versions of the same
/// paragraphs, the first of which is paragraph `first` (`changedRanges`).
pub fn changed(before: &[Para], after: &[Para], first: usize) -> Vec<(Pos, Pos)> {
    let mut out: Vec<(Pos, Pos)> = Vec::new();
    for (k, (x, y)) in before.iter().zip(after).enumerate() {
        let marks = |p: &Para| p.runs.iter().enumerate().flat_map(|(i, r)| std::iter::repeat_n(i, r.text.chars().count())).collect::<Vec<_>>();
        for (i, (a, b)) in marks(x).into_iter().zip(marks(y)).enumerate() {
            if x.runs[a].marks == y.runs[b].marks {
                continue;
            }
            let at = Pos::new(first + k, i);
            match out.last_mut() {
                Some(l) if l.1 == at => l.1.offset += 1,
                _ => out.push((at, Pos::new(first + k, i + 1))),
            }
        }
    }
    out
}

/// Where a place in the document went when its text changed from `old` (a
/// paragraph each); None when that text is gone.
pub fn moved(old: &[String], new: &[Para], p: Pos) -> Option<Pos> {
    let same = |a: usize, b: usize| new[b].text() == old[a];
    let least = old.len().min(new.len());
    let pre = (0..least).take_while(|&k| same(k, k)).count();
    if p.para < pre {
        return Some(p);
    }
    let post = (0..least - pre).take_while(|&k| same(old.len() - 1 - k, new.len() - 1 - k)).count();
    if p.para >= old.len() - post {
        return Some(Pos::new(p.para + new.len() - old.len(), p.offset));
    }
    if old.len() - pre - post != 1 || new.len() - pre - post != 1 {
        return None;
    }
    let (a, b): (Vec<char>, Vec<char>) = (old[pre].chars().collect(), new[pre].text().chars().collect());
    let head = a.iter().zip(&b).take_while(|(x, y)| x == y).count();
    let tail = a[head..].iter().rev().zip(b[head..].iter().rev()).take_while(|(x, y)| x == y).count();
    if p.offset <= head {
        Some(p)
    } else if p.offset >= a.len() - tail {
        Some(Pos::new(p.para, p.offset + b.len() - a.len()))
    } else {
        None
    }
}

// ---------- hover select ----------

/// The word (or, `exact`, the point) a span grows from.
#[derive(Clone, Copy, Debug, PartialEq)]
pub struct Anchor {
    pub from: Pos,
    pub to: Pos,
    pub point: Pos,
    pub exact: bool,
}

impl Anchor {
    pub fn at(doc: &Doc, p: Pos, exact: bool) -> Option<Anchor> {
        if exact {
            unit_at(doc, p, false)?;
            return Some(Anchor { from: p, to: p, point: p, exact });
        }
        let (aimed, _) = pointed(doc, p)?;
        let (w, _) = unit_at(doc, aimed.from, true)?;
        Some(Anchor { from: w.from, to: w.to, point: p, exact })
    }

    fn left(&self) -> Pos {
        if self.exact { self.point } else { self.from }
    }

    fn right(&self) -> Pos {
        if self.exact { self.point } else { self.to }
    }

    pub fn holds(&self, head: Pos) -> bool {
        self.left() <= head && head <= self.right()
    }

    /// Where the span ends when the pointer is at `p`: the outer edge of the
    /// word there.
    pub fn head_for(&self, doc: &Doc, p: Pos, exact: bool) -> Pos {
        let (right, left) = (p >= self.right(), p <= self.left());
        if !right && !left || exact {
            return p;
        }
        match unit_at(doc, p, false) {
            Some((u, _)) => if right { u.to } else { u.from },
            None => p,
        }
    }

    /// The span with its far end at `head`: (anchor, head). The word it
    /// started on stays whole.
    pub fn span(&self, head: Pos) -> (Pos, Pos) {
        if head > self.right() {
            (self.left(), head)
        } else if head < self.left() {
            (self.right(), head)
        } else {
            (self.from, self.to)
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Step {
    Word,
    Letter,
    Phrase,
}

/// The blocks a span can reach and the words in them.
pub struct Phrases {
    pub blocks: Vec<Block>,
    pub words: Vec<Span>,
}

const PHRASE_MAX: usize = 10;
const JOINERS: [&str; 17] = ["and", "or", "but", "that", "which", "who", "because", "although", "though", "while", "if", "unless", "until", "when", "where", "since", "than"];

impl Phrases {
    pub fn new(blocks: Vec<Block>) -> Phrases {
        let words = words(&blocks);
        Phrases { blocks, words }
    }

    fn block(&self, para: usize) -> Option<&Block> {
        self.blocks.iter().find(|b| b.para == para)
    }

    /// Word `i` ends a phrase: at a clause mark, a change of formatting or
    /// the paragraph's end.
    pub fn breaks_after(&self, i: usize) -> bool {
        let Some(w) = self.words.get(i) else { return false };
        let Some(next) = self.words.get(i + 1).filter(|n| n.from.para == w.from.para) else { return true };
        let Some(b) = self.block(w.from.para) else { return true };
        let gap = &b.text[w.to.offset..next.from.offset];
        let mark = gap.iter().any(|c| ",;:()[]{}\"\u{201c}\u{201d}\u{ab}\u{bb}\u{2014}\u{2013}\u{2026}!?.".contains(*c)) || gap.windows(3).any(|w| w[0].is_whitespace() && w[1] == '-' && w[2].is_whitespace());
        gap.iter().any(|c| c.is_whitespace()) && mark || b.fmt[w.to.offset - 1] != b.fmt[next.from.offset]
    }

    fn joiner_follows(&self, i: usize) -> bool {
        self.words.get(i + 1).and_then(|n| Some((n, self.block(n.from.para)?))).is_some_and(|(n, b)| {
            let w: String = b.text[n.from.offset..n.to.offset].iter().collect();
            JOINERS.contains(&w.to_lowercase().as_str())
        })
    }

    pub fn end_from(&self, i: usize) -> usize {
        let mut soft = None;
        for j in i..self.words.len() {
            if self.breaks_after(j) {
                return j;
            }
            if j - i + 1 >= PHRASE_MAX {
                return soft.unwrap_or(j);
            }
            if self.joiner_follows(j) {
                soft = Some(j);
            }
        }
        self.words.len().saturating_sub(1)
    }

    pub fn start_from(&self, i: usize) -> usize {
        let mut soft = None;
        for j in (0..=i).rev() {
            if j == 0 || self.breaks_after(j - 1) {
                return j;
            }
            if i - j + 1 >= PHRASE_MAX {
                return soft.unwrap_or(j);
            }
            if self.joiner_follows(j - 1) {
                soft = Some(j);
            }
        }
        0
    }

    fn ending_after(&self, p: Pos) -> Option<usize> {
        Some(self.words.partition_point(|w| w.to <= p)).filter(|&k| k < self.words.len())
    }

    fn starting_before(&self, p: Pos) -> Option<usize> {
        self.words.partition_point(|w| w.from < p).checked_sub(1)
    }

    /// The far end when the pointer is on the word from `from` to `to` and
    /// phrases are taken whole.
    pub fn head_for(&self, a: &Anchor, from: Pos, to: Pos) -> Pos {
        if from >= a.right() {
            self.ending_after(from).map_or(to, |k| self.words[self.end_from(k)].to)
        } else if to <= a.left() {
            self.starting_before(to).map_or(from, |k| self.words[self.start_from(k)].from)
        } else {
            a.point
        }
    }

    /// The far end is somewhere spans usually end.
    pub fn rests_on_boundary(&self, a: &Anchor, head: Pos) -> bool {
        if head > a.right() {
            self.starting_before(head).is_some_and(|k| self.words[k].to <= head && self.breaks_after(k))
        } else if head < a.left() {
            self.ending_after(head).is_some_and(|k| self.words[k].from >= head && (k == 0 || self.breaks_after(k - 1)))
        } else {
            false
        }
    }

    fn letter(&self, p: Pos, fwd: bool) -> Option<Pos> {
        let k = self.blocks.iter().position(|b| b.para == p.para)?;
        if fwd {
            return if p.offset < self.blocks[k].text.len() { Some(Pos::new(p.para, p.offset + 1)) } else { self.blocks.get(k + 1).map(|b| Pos::new(b.para, 0)) };
        }
        if p.offset > 0 {
            return Some(Pos::new(p.para, p.offset - 1));
        }
        let b = &self.blocks[k.checked_sub(1)?];
        Some(Pos::new(b.para, b.text.len()))
    }

    /// The far end one step on; None where it can't go.
    pub fn step(&self, a: &Anchor, head: Pos, fwd: bool, unit: Step) -> Option<Pos> {
        let (l, r, on) = (a.left(), a.right(), a.holds(head));
        let ws = &self.words;
        let next = match (unit, fwd) {
            (Step::Letter, _) => self.letter(if !on { head } else if fwd { r } else { l }, fwd),
            (Step::Phrase, true) => {
                let k = self.ending_after(if on { r } else { head });
                if on || head > r {
                    k.map(|k| ws[self.end_from(k)].to)
                } else {
                    Some(k.and_then(|k| ws.get(self.end_from(k) + 1)).filter(|w| w.from < l).map_or(l, |w| w.from))
                }
            }
            (Step::Phrase, false) => {
                let k = self.starting_before(if on { l } else { head });
                if on || head < l {
                    k.map(|k| ws[self.start_from(k)].from)
                } else {
                    let before = k.map(|k| self.start_from(k)).and_then(|s| s.checked_sub(1)).map(|k| ws[k]);
                    Some(before.filter(|w| w.to > r).map_or(r, |w| w.to))
                }
            }
            (Step::Word, true) if on || head > r => {
                let from = if on { r } else { head };
                self.ending_after(from).map(|k| ws[k].to)
            }
            // Coming back: to the start of the next word, no further than the anchor.
            (Step::Word, true) => Some(ws.iter().map(|w| w.from).find(|f| *f > head).filter(|f| *f < l).unwrap_or(l)),
            (Step::Word, false) if on || head < l => self.starting_before(if on { l } else { head }).map(|k| ws[k].from),
            (Step::Word, false) => Some(ws.iter().rev().map(|w| w.to).find(|t| *t < head).filter(|t| *t > r).unwrap_or(r)),
        }?;
        (next != head).then_some(next)
    }
}

/// One wheel movement, as the window system reports it.
#[derive(Clone, Copy, Debug)]
pub struct Wheel {
    pub dx: f32,
    /// Down is positive.
    pub dy: f32,
    /// Whole notches of an ordinary wheel, when it says so.
    pub notches: Option<f32>,
    pub time: f64,
}

/// Turns wheel movement into steps (`WheelReader`). `auto` leaves a trackpad
/// to scroll the page; `on` takes that too, more slowly.
#[derive(Default, Clone, Debug)]
pub struct WheelReader {
    total: f32,
    last: Option<f64>,
    dir: i32,
    stepped: Option<f64>,
    trackpad: bool,
}

impl WheelReader {
    pub fn reset(&mut self) {
        *self = WheelReader { stepped: self.stepped, ..Default::default() };
    }

    /// Steps to take, or None when the movement is the page's to scroll by.
    pub fn read(&mut self, w: Wheel, mode: &str, step: f32) -> Option<i32> {
        if mode == "off" {
            return None;
        }
        let auto = mode != "on";
        if self.last.is_none_or(|t| w.time - t > 0.2) {
            (self.total, self.dir, self.trackpad) = (0.0, 0, false);
        }
        self.last = Some(w.time);
        let notches = w.notches.unwrap_or(0.0).abs();
        if w.dy == 0.0 && notches == 0.0 {
            self.trackpad |= auto && w.dx != 0.0;
            return if auto { None } else { Some(0) };
        }
        let dir = if w.notches.unwrap_or(w.dy) > 0.0 { 1 } else { -1 };
        if dir != self.dir {
            self.total = 0.0;
        }
        self.dir = dir;
        if auto {
            self.trackpad |= !(w.dx == 0.0 && (notches > 0.0 || w.dy.abs() >= 50.0));
            if self.trackpad {
                return None;
            }
        }
        let slow = !auto && notches == 0.0;
        let step = step.max(1.0) * if slow { 3.0 } else { 1.0 };
        self.total += if notches > 0.0 { notches * step } else { w.dy.abs() };
        let mut n = (self.total / step + 1e-4) as i32;
        if n == 0 {
            return Some(0);
        }
        let gap = if slow { 0.1 } else { 0.02 };
        let allowed = self.stepped.map_or(n, |t| ((w.time - t) / gap) as i32);
        n = n.min(allowed.max(0)).min(4);
        self.total = (self.total - n as f32 * step).clamp(0.0, step - 1e-3);
        if n > 0 {
            self.stepped = Some(w.time);
        }
        Some(dir * n)
    }
}

// ---------- hat mode ----------

const HOME_ROW_FIRST: &str = "asdfjghwerutyzxcvmnb";
const TRIMMED_MIN: usize = 12;

/// The letters labels use, less those that are a command's bare key.
pub fn hat_letters(alphabetical: bool, taken: &[char]) -> Vec<char> {
    let mut v: Vec<char> = HOME_ROW_FIRST.chars().filter(|c| !taken.contains(c)).collect();
    if alphabetical {
        v.sort_unstable();
    }
    v
}

/// The paragraphs of a card that hat mode labels: its body, or the analytic
/// itself.
pub fn hat_blocks(doc: &Doc, head: usize) -> Vec<Block> {
    if doc.paras[head].kind == Kind::Analytic {
        return vec![Block::of(doc, head)];
    }
    doc.card_range(head).filter(|&k| doc.paras[k].kind == Kind::Normal && !doc.paras[k].has_cite()).map(|k| Block::of(doc, k)).collect()
}

/// The card (or analytic) the caret is in, for hat mode.
pub fn hat_card(doc: &Doc, para: usize) -> Option<usize> {
    let h = (0..=para).rev().find(|&k| doc.paras[k].kind.is_heading() || doc.paras[k].kind == Kind::Analytic)?;
    match doc.paras[h].kind {
        Kind::Tag => doc.card_range(h).contains(&para).then_some(h),
        Kind::Analytic if h == para => Some(h),
        _ => None,
    }
}

fn sentence_ends_after(p: &Phrases, i: usize) -> bool {
    let Some(w) = p.words.get(i) else { return false };
    let Some(next) = p.words.get(i + 1).filter(|n| n.from.para == w.from.para) else { return true };
    let Some(b) = p.block(w.from.para) else { return false };
    let gap = &b.text[w.to.offset..next.from.offset];
    gap.iter().enumerate().filter(|(_, c)| ".!?\u{2026}".contains(**c)).any(|(k, _)| {
        let after = gap[k + 1..].iter().find(|c| !"\"'\u{201d}\u{2019})]".contains(**c));
        after.is_none_or(|c| c.is_whitespace())
    })
}

/// How many words are labelled from word `start` on.
pub fn window_count(p: &Phrases, start: usize, letters: usize, trim: bool) -> usize {
    if start >= p.words.len() {
        return 0;
    }
    let n = letters.min(p.words.len() - start);
    if trim && start + n < p.words.len() {
        if let Some(t) = (TRIMMED_MIN..=n).rev().find(|t| sentence_ends_after(p, start + t - 1)) {
            return t;
        }
    }
    n
}

/// The word at `p`, or the next one, or the last.
pub fn word_index(words: &[Span], p: Pos) -> usize {
    words.partition_point(|w| w.to <= p).min(words.len().saturating_sub(1))
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Move {
    Next,
    Prev,
    NextParagraph,
    PrevParagraph,
    Home,
}

/// Where the labels start after a move; None at the card's edge.
pub fn move_window(p: &Phrases, start: usize, shown: usize, mv: Move, letters: usize, trim: bool) -> Option<usize> {
    let para = |i: usize| p.words[i].from.para;
    let n = p.words.len();
    if n == 0 {
        return None;
    }
    match mv {
        Move::Home => (start != 0).then_some(0),
        Move::Next => Some(start + shown.max(1)).filter(|s| *s < n),
        Move::Prev if start == 0 => None,
        Move::Prev => {
            let floor = start.saturating_sub(letters.max(1));
            (floor..start).find(|&s| s + window_count(p, s, letters, trim) == start).or(Some(floor))
        }
        Move::NextParagraph => (start + 1..n).find(|&i| para(i) != para(start)),
        Move::PrevParagraph => {
            let first_of = |i: usize| (0..=i).rev().take_while(|&k| para(k) == para(i)).last().unwrap_or(i);
            let first = first_of(start);
            if first < start { Some(first) } else { first.checked_sub(1).map(first_of) }
        }
    }
}

/// The letters marked inside one word, each step undoable.
#[derive(Clone, Default, Debug, PartialEq)]
pub struct Letters {
    pub steps: Vec<Vec<usize>>,
    /// The key fits several letters: which, and whether it ended a range.
    pub tie: Option<(Vec<usize>, bool)>,
}

impl Letters {
    pub fn marked(&self) -> BTreeSet<usize> {
        self.steps.iter().flatten().copied().collect()
    }

    /// Neighbouring marked letters as ranges.
    pub fn runs(&self) -> Vec<(usize, usize)> {
        let mut out: Vec<(usize, usize)> = Vec::new();
        for i in self.marked() {
            match out.last_mut() {
                Some(l) if l.1 == i => l.1 = i + 1,
                _ => out.push((i, i + 1)),
            }
        }
        out
    }

    /// The letters from `a` to `b`, `a` first, that aren't marked yet.
    fn between(a: usize, b: usize, marked: &BTreeSet<usize>) -> Vec<usize> {
        let mut v: Vec<usize> = (a.min(b)..=a.max(b)).filter(|i| !marked.contains(i)).collect();
        if b < a {
            v.reverse();
        }
        v
    }

    /// Type a letter (or a digit, to say which); None when it isn't there.
    pub fn mark(&self, word: &[char], key: char, shift: bool) -> Option<Letters> {
        let last = |steps: &[Vec<usize>]| steps.last().and_then(|s| s.last().copied());
        if let (Some((c, range)), Some(d @ 1..=9)) = (&self.tie, key.to_digit(10)) {
            let pick = *c.get(d as usize - 1)?;
            let mut steps = self.steps[..self.steps.len() - 1].to_vec();
            let add = if *range { Self::between(last(&steps)?, pick, &steps.iter().flatten().copied().collect()) } else { vec![pick] };
            steps.push(add);
            return Some(Letters { steps, tie: self.tie.clone() });
        }
        let marked = self.marked();
        let fold = |c: char| c.to_lowercase().next();
        let here: Vec<usize> = (0..word.len()).filter(|i| fold(word[*i]) == fold(key) && !marked.contains(i)).collect();
        let first = *here.first()?;
        let mut steps = self.steps.clone();
        let (add, options, range) = match last(&self.steps).filter(|_| shift) {
            Some(a) => {
                let mut c: Vec<usize> = here.iter().copied().filter(|i| *i > a).collect();
                if c.is_empty() {
                    c = here.iter().rev().copied().filter(|i| *i < a).collect();
                }
                (Self::between(a, *c.first()?, &marked), c, true)
            }
            None => (vec![first], here, false),
        };
        steps.push(add);
        Some(Letters { steps, tie: (options.len() > 1).then_some((options, range)) })
    }

    pub fn unmark(&self) -> Letters {
        Letters { steps: self.steps[..self.steps.len().saturating_sub(1)].to_vec(), tie: None }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Marks, Para, Run};

    fn p(k: usize, o: usize) -> Pos {
        Pos::new(k, o)
    }

    fn card() -> Doc {
        Doc::new(vec![
            Para::text_para(Kind::Tag, "Growth is good"),
            Para::text_para(Kind::Normal, "One two, three four and five."),
            Para::text_para(Kind::Normal, "Six"),
            Para::text_para(Kind::Tag, "Next"),
        ])
    }

    #[test]
    fn a_gap_stands_for_the_word_beside_it() {
        let d = card();
        let at = |o| pointed(&d, p(1, o)).map(|(s, gap)| (s.from.offset, s.to.offset, gap));
        assert_eq!(at(1), Some((0, 3, false)));
        assert_eq!(at(3), Some((0, 3, false)), "before the space: the word it ends");
        assert_eq!(at(7), Some((7, 8, false)), "a comma is its own");
        assert_eq!(at(99), Some((28, 29, false)));
        assert_eq!(pointed(&Doc::new(vec![Para::text_para(Kind::Normal, "")]), p(0, 0)), None);
        assert_eq!(reach(&d, 2).iter().map(|b| b.para).collect::<Vec<_>>(), [0, 1, 2]);
        assert_eq!(count_words(&d, p(0, 7), p(1, 7)), 4);
    }

    #[test]
    fn a_span_keeps_the_word_it_started_on() {
        let d = card();
        let a = Anchor::at(&d, p(1, 5), false).unwrap();
        assert_eq!((a.from, a.to), (p(1, 4), p(1, 7)), "the comma isn't a space");
        assert_eq!(a.span(a.point), (p(1, 4), p(1, 7)));
        assert_eq!(a.span(a.head_for(&d, p(1, 10), false)), (p(1, 4), p(1, 14)));
        assert_eq!(a.span(a.head_for(&d, p(1, 1), false)), (p(1, 7), p(1, 0)));
        let x = Anchor::at(&d, p(1, 5), true).unwrap();
        assert_eq!(x.span(x.head_for(&d, p(1, 11), true)), (p(1, 5), p(1, 11)));
    }

    #[test]
    fn places_follow_the_text() {
        let old: Vec<String> = ["a", "one two three", "z"].map(String::from).to_vec();
        let to = |t: &[&str], q: Pos| moved(&old, &t.iter().map(|s| Para::text_para(Kind::Normal, s)).collect::<Vec<_>>(), q);
        assert_eq!(to(&["new", "a", "one two three", "z"], p(1, 4)), Some(p(2, 4)));
        assert_eq!(to(&["a", "one big two three", "z"], p(1, 4)), Some(p(1, 4)));
        assert_eq!(to(&["a", "one big two three", "z"], p(1, 7)), Some(p(1, 11)));
        assert_eq!(to(&["a", "one three", "z"], p(1, 6)), None);
        assert_eq!(to(&["a", "z"], p(1, 0)), None);
        assert_eq!(to(&["z"], p(2, 1)), Some(p(0, 1)));
    }

    #[test]
    fn what_a_format_changed() {
        let a = [Para::text_para(Kind::Normal, "one two")];
        let mut b = a.clone();
        b[0].runs = vec![Run::new("one ", Marks::default()), Run::new("two", Marks { highlight: Some("yellow".into()), ..Default::default() })];
        assert_eq!(changed(&a, &b, 5), [(p(5, 4), p(5, 7))]);
        assert_eq!((carrying(&a, HIGHLIGHT), carrying(&b, HIGHLIGHT)), (0, 3));
    }

    #[test]
    fn the_wheel_steps_out_and_back() {
        let d = card();
        let m = Phrases::new(reach(&d, 1));
        let a = Anchor::at(&d, p(1, 5), false).unwrap();
        let walk = |mut h: Pos, fwd, unit, n: usize| {
            let mut out = Vec::new();
            for _ in 0..n {
                let Some(x) = m.step(&a, h, fwd, unit) else { break };
                h = x;
                out.push((h.para, h.offset));
            }
            out
        };
        assert_eq!(walk(a.point, true, Step::Word, 9), [(1, 14), (1, 19), (1, 23), (1, 28), (2, 3)]);
        assert_eq!(walk(p(1, 23), false, Step::Word, 4), [(1, 19), (1, 14), (1, 7), (1, 0)], "back through the anchor and out the other side");
        assert_eq!(walk(p(0, 7), true, Step::Word, 4), [(0, 10), (1, 0), (1, 4), (1, 14)]);
        assert_eq!(walk(a.point, true, Step::Letter, 2), [(1, 8), (1, 9)]);
        assert_eq!(walk(a.point, true, Step::Phrase, 3), [(1, 28), (2, 3)]);
        assert_eq!(walk(a.point, false, Step::Phrase, 3), [(1, 0), (0, 0)]);
        assert!(m.rests_on_boundary(&a, p(1, 28)) && !m.rests_on_boundary(&a, p(1, 19)));
        assert_eq!(m.head_for(&a, p(1, 9), p(1, 14)), p(1, 28));
    }

    #[test]
    fn phrases_end_at_formatting_and_joiners() {
        let u = Marks { evidence: Some(Evidence::Underline), ..Default::default() };
        let mut q = Para::text_para(Kind::Normal, "a b ");
        q.runs.push(Run::new("c d", u));
        let m = Phrases::new(vec![Block::of(&Doc::new(vec![q]), 0)]);
        assert_eq!(m.end_from(0), 1);
        let long = Phrases::new(vec![Block::of(&Doc::new(vec![Para::text_para(Kind::Normal, "one two three four and six seven eight nine ten eleven twelve")]), 0)]);
        assert_eq!(long.end_from(0), 3, "before the joiner, once it is too long");
        assert_eq!(long.end_from(5), 11);
    }

    #[test]
    fn a_wheel_steps_and_a_trackpad_scrolls() {
        let w = |dy, notches, time| Wheel { dx: 0.0, dy, notches, time };
        let mut r = WheelReader::default();
        assert_eq!(r.read(w(40.0, Some(1.0), 0.0), "auto", 100.0), Some(1));
        assert_eq!(r.read(w(-40.0, Some(-1.0), 0.05), "auto", 100.0), Some(-1));
        assert_eq!(r.read(w(3.0, None, 1.0), "auto", 100.0), None);
        assert_eq!(r.read(w(90.0, None, 1.1), "auto", 100.0), None, "still that gesture");
        let mut r = WheelReader::default();
        assert_eq!(r.read(w(150.0, None, 0.0), "on", 100.0), Some(0));
        assert_eq!(r.read(w(150.0, None, 0.05), "on", 100.0), Some(1), "three times as far");
        assert_eq!(r.read(w(9.0, None, 0.1), "off", 100.0), None);
    }

    #[test]
    fn labels_stop_at_a_sentence_and_move() {
        let text = "a b c d e f g h i j k l m. n o p q r s t u v w x y z";
        let d = Doc::new(vec![Para::text_para(Kind::Tag, "t"), Para::text_para(Kind::Normal, text), Para::text_para(Kind::Normal, "yes no")]);
        assert_eq!((hat_card(&d, 1), hat_card(&d, 0)), (Some(0), Some(0)));
        let m = Phrases::new(hat_blocks(&d, 0));
        assert_eq!(m.words.len(), 28);
        assert_eq!(window_count(&m, 0, 20, true), 13);
        assert_eq!(window_count(&m, 0, 20, false), 20);
        let mv = |s, k| move_window(&m, s, window_count(&m, s, 20, true), k, 20, true);
        assert_eq!(mv(0, Move::Next), Some(13));
        assert_eq!(mv(13, Move::Prev), Some(0));
        assert_eq!(mv(13, Move::NextParagraph), Some(26));
        assert_eq!(mv(26, Move::PrevParagraph), Some(0));
        assert_eq!((mv(13, Move::PrevParagraph), mv(0, Move::PrevParagraph), mv(0, Move::Home)), (Some(0), None, None));
        assert_eq!(hat_letters(false, &['a', 'f'])[..3], ['s', 'd', 'j']);
        assert_eq!(hat_letters(true, &[])[..3], ['a', 'b', 'c']);
    }

    #[test]
    fn letters_inside_a_word() {
        let w: Vec<char> = "Banana".chars().collect();
        let a = Letters::default().mark(&w, 'a', false).unwrap();
        assert_eq!(a.runs(), [(1, 2)]);
        assert_eq!(a.tie, Some((vec![1, 3, 5], false)));
        assert_eq!(a.mark(&w, '2', false).unwrap().runs(), [(3, 4)]);
        let b = Letters::default().mark(&w, 'b', false).unwrap();
        let r = b.mark(&w, 'n', true).unwrap();
        assert_eq!(r.runs(), [(0, 3)]);
        assert_eq!(r.mark(&w, '2', false).unwrap().runs(), [(0, 5)]);
        assert_eq!(r.unmark().runs(), [(0, 1)]);
        assert_eq!(b.mark(&w, 'z', false), None);
    }
}
