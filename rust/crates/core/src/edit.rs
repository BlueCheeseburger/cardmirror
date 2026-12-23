//! Editing operations on [`Doc`]. Positions are (paragraph, char offset).

use crate::model::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, PartialOrd, Ord, Hash)]
pub struct Pos {
    pub para: usize,
    pub offset: usize,
}

impl Pos {
    pub fn new(para: usize, offset: usize) -> Self {
        Pos { para, offset }
    }
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Selection {
    pub anchor: Pos,
    pub head: Pos,
}

impl Selection {
    pub fn caret(p: Pos) -> Self {
        Selection { anchor: p, head: p }
    }
    pub fn is_empty(&self) -> bool {
        self.anchor == self.head
    }
    pub fn from(&self) -> Pos {
        self.anchor.min(self.head)
    }
    pub fn to(&self) -> Pos {
        self.anchor.max(self.head)
    }
}

impl Doc {
    pub fn clamp(&self, p: Pos) -> Pos {
        let para = p.para.min(self.paras.len().saturating_sub(1));
        Pos { para, offset: p.offset.min(self.paras[para].len()) }
    }

    pub fn start(&self) -> Pos {
        Pos::new(0, 0)
    }

    pub fn end(&self) -> Pos {
        let last = self.paras.len() - 1;
        Pos::new(last, self.paras[last].len())
    }

    /// Insert text with the given marks. Newlines split paragraphs.
    /// Returns the position after the inserted text.
    pub fn insert_text(&mut self, at: Pos, text: &str, marks: &Marks) -> Pos {
        let mut at = self.clamp(at);
        if self.paras[at.para].kind == Kind::Raw {
            self.paras.insert(at.para + 1, Para::new(Kind::Normal, Vec::new()));
            at = Pos::new(at.para + 1, 0);
        }
        let text = text.replace("\r\n", "\n").replace('\r', "\n");
        let mut first = true;
        for line in text.split('\n') {
            if !first {
                at = self.split_para(at);
            }
            first = false;
            if line.is_empty() {
                continue;
            }
            let p = &mut self.paras[at.para];
            let i = p.split_at(at.offset);
            p.runs.insert(i, Run::new(line, marks.clone()));
            p.normalize();
            at.offset += line.chars().count();
        }
        at
    }

    /// Split the paragraph at `at` (Enter). Returns the start of the new
    /// paragraph.
    pub fn split_para(&mut self, at: Pos) -> Pos {
        let at = self.clamp(at);
        let p = &mut self.paras[at.para];
        if p.kind == Kind::Raw {
            self.paras.insert(at.para + 1, Para::new(Kind::Normal, Vec::new()));
            return Pos::new(at.para + 1, 0);
        }
        let len = p.len();
        // Enter at the very start of a non-empty paragraph opens an empty
        // paragraph of the same kind above it, like Word.
        if at.offset == 0 && len > 0 {
            let mut above = Para::new(p.kind, Vec::new());
            above.indent = p.indent;
            above.zone = p.zone;
            if p.kind.is_heading() {
                above.id = Some(new_heading_id());
            }
            self.paras.insert(at.para, above);
            return Pos::new(at.para + 1, 0);
        }
        let i = p.split_at(at.offset);
        let tail: Vec<Run> = p.runs.split_off(i);
        p.normalize();
        // Enter at the end of a heading (or undertag) continues in body
        // text; splitting in the middle keeps the kind, like Word's
        // "next style" rule.
        let kind = if tail.is_empty() { Kind::Normal } else { p.kind };
        let mut np = Para::new(kind, tail);
        np.zone = p.zone;
        np.indent = if kind == p.kind { p.indent } else { 0 };
        np.spacing = if p.kind == Kind::Normal { p.spacing.clone() } else { Vec::new() };
        self.paras.insert(at.para + 1, np);
        Pos::new(at.para + 1, 0)
    }

    /// Delete `[from, to)`. Returns `from`.
    pub fn delete(&mut self, from: Pos, to: Pos) -> Pos {
        let (from, to) = (self.clamp(from.min(to)), self.clamp(from.max(to)));
        if from == to {
            return from;
        }
        if from.para == to.para {
            let p = &mut self.paras[from.para];
            let a = p.split_at(from.offset);
            let b = p.split_at(to.offset);
            p.runs.drain(a..b);
            p.normalize();
            return from;
        }
        // Tail of the last paragraph joins the first.
        let mut last = self.paras[to.para].clone();
        let i = last.split_at(to.offset);
        let tail: Vec<Run> = last.runs.split_off(i);
        let first_is_raw = self.paras[from.para].kind == Kind::Raw;
        self.paras.drain(from.para + 1..=to.para);
        if first_is_raw {
            if from.offset == 0 {
                // The whole raw block is inside the deletion.
                let mut np = Para::new(last.kind, tail);
                np.id = last.id.clone();
                np.indent = last.indent;
                self.paras[from.para] = np;
            } else if !tail.is_empty() {
                self.paras.insert(from.para + 1, Para::new(last.kind, tail));
            }
            self.ensure_nonempty();
            return from;
        }
        let p = &mut self.paras[from.para];
        let a = p.split_at(from.offset);
        p.runs.truncate(a);
        p.runs.extend(tail);
        p.normalize();
        from
    }

    /// Paragraphs covering `[from, to)`, trimmed to the range.
    pub fn slice(&self, from: Pos, to: Pos) -> Vec<Para> {
        let (from, to) = (self.clamp(from.min(to)), self.clamp(from.max(to)));
        let mut out = Vec::new();
        for i in from.para..=to.para {
            let mut p = self.paras[i].clone();
            if p.kind != Kind::Raw {
                let end = if i == to.para { to.offset } else { p.len() };
                let b = p.split_at(end);
                p.runs.truncate(b);
                if i == from.para {
                    let a = p.split_at(from.offset);
                    p.runs.drain(..a);
                }
                p.normalize();
            }
            out.push(p);
        }
        out
    }

    /// Plain text of `[from, to)`, paragraphs separated by newlines.
    pub fn text_in(&self, from: Pos, to: Pos) -> String {
        self.slice(from, to)
            .iter()
            .map(|p| if p.kind == Kind::Raw { p.raw_label.clone() } else { p.text() })
            .collect::<Vec<_>>()
            .join("\n")
    }

    /// Insert copied paragraphs at `at` (rich paste). The first paragraph's
    /// runs merge into the paragraph at `at`; the last paragraph's kind is
    /// kept for the tail. Heading ids are re-minted so a paste never
    /// duplicates an id. Returns the position after the paste.
    pub fn insert_slice(&mut self, at: Pos, slice: &[Para]) -> Pos {
        let mut at = self.clamp(at);
        if slice.is_empty() {
            return at;
        }
        let mut slice: Vec<Para> = slice.to_vec();
        for p in &mut slice {
            if p.kind.is_heading() {
                p.id = Some(new_heading_id());
            }
            p.touch();
        }
        if slice.len() == 1 && slice[0].kind != Kind::Raw {
            let runs = slice.remove(0).runs;
            let p = &mut self.paras[at.para];
            if p.kind == Kind::Raw {
                return self.insert_slice(at, &[Para::new(Kind::Normal, runs)]);
            }
            let i = p.split_at(at.offset);
            let n: usize = runs.iter().map(|r| r.text.chars().count()).sum();
            for (k, r) in runs.into_iter().enumerate() {
                p.runs.insert(i + k, r);
            }
            p.normalize();
            at.offset += n;
            return at;
        }
        // Multi-paragraph: split at the insertion point, then splice.
        let target_empty = self.paras[at.para].is_empty();
        if target_empty && self.paras[at.para].kind != Kind::Raw {
            let n = slice.len();
            let last_len = slice[n - 1].len();
            self.paras.splice(at.para..=at.para, slice);
            return Pos::new(at.para + n - 1, last_len);
        }
        let (head_idx, tail_para) = if self.paras[at.para].kind == Kind::Raw {
            (at.para, None)
        } else {
            let p = &mut self.paras[at.para];
            let i = p.split_at(at.offset);
            let tail = p.runs.split_off(i);
            p.normalize();
            (at.para, Some(tail))
        };
        let mut insert_at = head_idx + 1;
        let mut items = slice.into_iter().peekable();
        // First slice para merges into the head (if text).
        if let Some(first) = items.peek() {
            if first.kind != Kind::Raw && self.paras[head_idx].kind != Kind::Raw {
                let first = items.next().unwrap();
                let p = &mut self.paras[head_idx];
                if p.is_empty() {
                    p.kind = first.kind;
                    p.id = first.id.clone();
                }
                p.runs.extend(first.runs);
                p.normalize();
            }
        }
        let mut last_pos = Pos::new(head_idx, self.paras[head_idx].len());
        for p in items {
            let len = p.len();
            self.paras.insert(insert_at, p);
            last_pos = Pos::new(insert_at, len);
            insert_at += 1;
        }
        if let Some(tail) = tail_para {
            if !tail.is_empty() {
                let lp = &mut self.paras[last_pos.para];
                if lp.kind == Kind::Raw {
                    self.paras.insert(last_pos.para + 1, Para::new(Kind::Normal, tail));
                } else {
                    lp.runs.extend(tail);
                    lp.normalize();
                }
            }
        }
        last_pos
    }

    /// Insert whole paragraphs as their own blocks (quick cards, send to
    /// speech): after the paragraph when the cursor is at its end, before it
    /// at its start, replacing it when it is empty, else splitting it.
    /// Never merges into the paragraph at `at`. Returns the end of the
    /// last inserted paragraph.
    pub fn insert_blocks(&mut self, at: Pos, paras: &[Para]) -> Pos {
        let at = self.clamp(at);
        if paras.is_empty() {
            return at;
        }
        let mut items: Vec<Para> = paras.to_vec();
        for p in &mut items {
            if p.kind.is_heading() {
                p.id = Some(new_heading_id());
            }
            p.touch();
        }
        let cur = &self.paras[at.para];
        let idx = if cur.kind != Kind::Raw && cur.is_empty() && cur.kind == Kind::Normal {
            self.paras.remove(at.para);
            at.para
        } else if cur.kind == Kind::Raw || at.offset >= cur.len() {
            at.para + 1
        } else if at.offset == 0 {
            at.para
        } else {
            self.split_para(at);
            at.para + 1
        };
        self.place_blocks(idx, items)
    }

    /// Insert paragraphs before paragraph `idx` (`idx == len` appends),
    /// touching nothing else. Returns the end of the last one.
    pub fn insert_blocks_before(&mut self, idx: usize, paras: &[Para]) -> Pos {
        let idx = idx.min(self.paras.len());
        let mut items: Vec<Para> = paras.to_vec();
        for p in &mut items {
            if p.kind.is_heading() {
                p.id = Some(new_heading_id());
            }
            p.touch();
        }
        self.place_blocks(idx, items)
    }

    /// Move whole paragraph ranges (in document order, not overlapping) to
    /// before paragraph `to` (`buildMoveTransaction`). Returns where the first
    /// one landed; `None` when `to` is inside one or nothing would change.
    pub fn move_ranges(&mut self, ranges: &[std::ops::Range<usize>], to: usize) -> Option<usize> {
        let (n, to) = (self.paras.len(), to.min(self.paras.len()));
        if ranges.is_empty() || ranges.iter().any(|r| to > r.start && to < r.end) {
            return None;
        }
        let stays = |i: &usize| !ranges.iter().any(|r| r.contains(i));
        let mut order: Vec<usize> = (0..to).filter(stays).collect();
        let at = order.len();
        order.extend(ranges.iter().cloned().flatten());
        order.extend((to..n).filter(stays));
        if order.iter().enumerate().all(|(k, i)| k == *i) {
            return None;
        }
        let mut old: Vec<Option<Para>> = std::mem::take(&mut self.paras).into_iter().map(Some).collect();
        self.paras = order.into_iter().map(|i| old[i].take().unwrap()).collect();
        Some(at)
    }

    /// Copy whole paragraph ranges to before paragraph `to`
    /// (`buildCopyTransaction`): new heading ids, and a linked copy stays
    /// linked under an id of its own. Returns where the first one landed.
    pub fn copy_ranges(&mut self, ranges: &[std::ops::Range<usize>], to: usize) -> Option<usize> {
        let to = to.min(self.paras.len());
        if ranges.is_empty() || ranges.iter().any(|r| to > r.start && to < r.end) {
            return None;
        }
        let mut items: Vec<Para> = ranges.iter().flat_map(|r| self.paras[r.clone()].to_vec()).collect();
        let mut zones: Vec<(u32, u32, bool)> = Vec::new();
        for p in &mut items {
            if p.kind.is_heading() {
                p.id = Some(new_heading_id());
            }
            if let Some(z) = p.zone {
                let known = zones.iter().find(|k| k.0 == z).map(|k| k.1);
                p.zone = Some(known.unwrap_or_else(|| {
                    let (new, edited) = (self.new_zone_id(), self.zone_edited(z));
                    if let Some(mut copy) = self.zone(z).cloned() {
                        copy.id = new;
                        self.zones.push(copy);
                    }
                    zones.push((z, new, edited));
                    new
                }));
            }
            p.touch();
        }
        self.place_blocks(to, items);
        // The hash a linked copy is compared with covers its heading ids.
        for (_, id, _) in zones.into_iter().filter(|z| !z.2) {
            let hash = crate::native::content_hash(&self.zone_paras(id));
            if let Some(z) = self.zones.iter_mut().find(|z| z.id == id) {
                z.source_content_hash = hash;
            }
        }
        Some(to)
    }

    fn place_blocks(&mut self, idx: usize, items: Vec<Para>) -> Pos {
        let n = items.len();
        for (k, p) in items.into_iter().enumerate() {
            self.paras.insert(idx + k, p);
        }
        let last = idx + n - 1;
        Pos::new(last, self.paras[last].len())
    }

    /// Where inserted paragraphs land near the caret so they never split
    /// the card it is in (`nearestValidInsertPos` in insert-position.ts).
    /// `Some(i)`: before paragraph `i` (`i == len` is the end). `None`:
    /// keep the caret (a lone body paragraph goes in inline).
    ///
    /// - Content led by a heading (a card, an analytic, a pocket / hat /
    ///   block) goes to the nearest outline slot for its level: the start
    ///   of any heading of that level or higher, or the end of the
    ///   document. `forward` takes the first slot at or after the caret.
    /// - Other multi-paragraph content goes to the nearer paragraph edge
    ///   around the caret (after a heading, which can't be split off).
    ///
    /// Distances are measured in the positions the ProseMirror document
    /// would have, so near-ties break the same way.
    pub fn insert_slot(&self, at: Pos, paras: &[Para], forward: bool) -> Option<usize> {
        let at = self.clamp(at);
        let lead = paras.first()?;
        // ProseMirror positions: a tag or analytic opens a wrapper (card /
        // analytic_unit) that the next heading or the end closes, so its
        // drop slot is one before its own start.
        let (mut starts, mut slots) = (Vec::with_capacity(self.paras.len()), Vec::with_capacity(self.paras.len()));
        let (mut acc, mut open) = (0usize, false);
        for p in &self.paras {
            if p.kind.is_heading() && open {
                acc += 1;
                open = false;
            }
            slots.push(acc);
            if matches!(p.kind, Kind::Tag | Kind::Analytic) {
                acc += 1;
                open = true;
            }
            starts.push(acc);
            acc += p.len() + 2;
        }
        let end_pos = acc + usize::from(open);
        let caret = starts[at.para] + 1 + at.offset;
        if let Some(level) = lead.kind.outline_level() {
            let mut best = (self.paras.len(), end_pos.abs_diff(caret));
            for (i, p) in self.paras.iter().enumerate() {
                if !p.kind.outline_level().is_some_and(|l| l <= level) {
                    continue;
                }
                if forward && slots[i] < caret {
                    continue;
                }
                let d = slots[i].abs_diff(caret);
                if d < best.1 {
                    best = (i, d);
                }
            }
            return Some(best.0);
        }
        if paras.len() == 1 && lead.kind == Kind::Normal {
            return None;
        }
        let cur = &self.paras[at.para];
        if cur.kind.is_heading() {
            return Some(at.para + 1);
        }
        // Before when the caret is no farther from the start than the end.
        Some(if at.offset + 1 <= cur.len() + 1 - at.offset { at.para } else { at.para + 1 })
    }

    /// Reading-position marker toggle (`buildToggleReadingMarkerTransaction`):
    /// on a marker, remove it; otherwise remove the other markers in this
    /// card (or paragraph) and insert a red `label` at the cursor. Returns
    /// the new cursor.
    pub fn toggle_reading_marker(&mut self, at: Pos, label: &str) -> Pos {
        let at = self.clamp(at);
        if let Some((a, b)) = marker_run_at(&self.paras[at.para], at.offset) {
            return self.delete(Pos::new(at.para, a), Pos::new(at.para, b));
        }
        // The card around the cursor, else just its paragraph.
        let mut h = at.para;
        while h > 0 && matches!(self.paras[h].kind, Kind::Normal | Kind::Undertag | Kind::Raw) {
            h -= 1;
        }
        let scope = if matches!(self.paras[h].kind, Kind::Tag | Kind::Analytic) { self.card_range(h) } else { at.para..at.para + 1 };
        let mut cursor = at;
        for i in scope.rev() {
            let mut runs: Vec<(usize, usize)> = Vec::new();
            let mut off = 0;
            for r in &self.paras[i].runs {
                let n = r.text.chars().count();
                if is_marker_run(r) {
                    runs.push((off, off + n));
                }
                off += n;
            }
            for (a, b) in runs.into_iter().rev() {
                self.delete(Pos::new(i, a), Pos::new(i, b));
                if i == cursor.para && cursor.offset >= b {
                    cursor.offset -= b - a;
                }
            }
        }
        let marks = Marks { color: Some(READING_MARKER_COLOR.into()), ..Default::default() };
        let p = &mut self.paras[cursor.para];
        let k = p.split_at(cursor.offset);
        p.runs.insert(k, Run::new(label, marks));
        // Keep the marker its own run even next to other red text.
        p.normalize();
        Pos::new(cursor.para, cursor.offset + label.chars().count())
    }

    /// Apply `f` to the marks of every run in `[from, to)`.
    pub fn apply_marks(&mut self, from: Pos, to: Pos, f: impl Fn(&mut Marks)) {
        let (from, to) = (self.clamp(from.min(to)), self.clamp(from.max(to)));
        for i in from.para..=to.para {
            let p = &mut self.paras[i];
            if p.kind == Kind::Raw {
                continue;
            }
            let start = if i == from.para { from.offset } else { 0 };
            let end = if i == to.para { to.offset } else { p.len() };
            if start >= end {
                continue;
            }
            let a = p.split_at(start);
            let b = p.split_at(end);
            for r in &mut p.runs[a..b] {
                f(&mut r.marks);
            }
            p.normalize();
        }
    }

    /// Alphabetize Selected Headings (`alphabetizeSlots`): the sections headed
    /// by `starts` are sorted by heading text and written back into the
    /// slots the selected sections occupied, in document order. Unselected
    /// sections never move. False when fewer than two sections or already in
    /// order.
    pub fn alphabetize_sections(&mut self, starts: &[usize]) -> bool {
        let mut slots: Vec<(std::ops::Range<usize>, String)> = Vec::new();
        let mut sorted_starts: Vec<usize> = starts.iter().copied().filter(|s| *s < self.paras.len() && self.paras[*s].kind.outline_level().is_some()).collect();
        sorted_starts.sort_unstable();
        sorted_starts.dedup();
        for s in sorted_starts {
            let r = self.section_range(s);
            // A section inside an already-chosen one is part of it.
            if slots.last().is_some_and(|(p, _)| r.start < p.end) {
                continue;
            }
            slots.push((r, self.paras[s].text()));
        }
        if slots.len() < 2 {
            return false;
        }
        let mut order: Vec<usize> = (0..slots.len()).collect();
        order.sort_by(|a, b| natural_cmp(&slots[*a].1, &slots[*b].1).then(a.cmp(b)));
        if order.iter().enumerate().all(|(i, o)| i == *o) {
            return false;
        }
        let contents: Vec<Vec<Para>> = order.iter().map(|o| self.paras[slots[*o].0.clone()].to_vec()).collect();
        for (i, (range, _)) in slots.iter().enumerate().rev() {
            self.paras.splice(range.clone(), contents[i].clone());
        }
        true
    }

    /// Like `apply_marks`, but the closure also gets the paragraph's kind
    /// (a run's effective size depends on it).
    pub fn apply_marks_kind(&mut self, from: Pos, to: Pos, f: impl Fn(Kind, &mut Marks)) {
        let (from, to) = (self.clamp(from.min(to)), self.clamp(from.max(to)));
        for i in from.para..=to.para {
            let p = &mut self.paras[i];
            if p.kind == Kind::Raw {
                continue;
            }
            let start = if i == from.para { from.offset } else { 0 };
            let end = if i == to.para { to.offset } else { p.len() };
            if start >= end {
                continue;
            }
            let kind = p.kind;
            let a = p.split_at(start);
            let b = p.split_at(end);
            for r in &mut p.runs[a..b] {
                f(kind, &mut r.marks);
            }
            p.normalize();
        }
    }

    /// Replace characters in `[from, to)` one for one (runs and marks stay).
    /// True when something changed.
    pub fn map_chars(&mut self, from: Pos, to: Pos, f: impl Fn(char) -> Option<char>) -> bool {
        let (from, to) = (self.clamp(from.min(to)), self.clamp(from.max(to)));
        let mut changed = false;
        for i in from.para..=to.para {
            let p = &mut self.paras[i];
            if p.kind == Kind::Raw {
                continue;
            }
            let start = if i == from.para { from.offset } else { 0 };
            let end = if i == to.para { to.offset } else { p.len() };
            if start >= end {
                continue;
            }
            let a = p.split_at(start);
            let b = p.split_at(end);
            for r in &mut p.runs[a..b] {
                if r.is_atom() {
                    continue;
                }
                let t: String = r.text.chars().map(|c| match f(c) {
                    Some(n) => {
                        changed = true;
                        n
                    }
                    None => c,
                }).collect();
                r.text = t;
            }
            p.normalize();
        }
        changed
    }

    /// True when every non-whitespace char in `[from, to)` satisfies `pred`.
    pub fn all_marks(&self, from: Pos, to: Pos, pred: impl Fn(&Marks) -> bool) -> bool {
        let mut any = false;
        for p in self.slice(from, to) {
            for r in &p.runs {
                if r.text.trim().is_empty() {
                    continue;
                }
                any = true;
                if !pred(&r.marks) {
                    return false;
                }
            }
        }
        any
    }

    /// Set the kind of every paragraph touching `[from, to]`.
    pub fn set_kind(&mut self, from: Pos, to: Pos, kind: Kind) {
        let (a, b) = (from.para.min(to.para), from.para.max(to.para));
        for i in a..=b.min(self.paras.len() - 1) {
            let p = &mut self.paras[i];
            if p.kind == Kind::Raw || p.kind == kind {
                continue;
            }
            let was_card = matches!(p.kind, Kind::Tag | Kind::Analytic);
            let is_card = matches!(kind, Kind::Tag | Kind::Analytic);
            if !(was_card && is_card) {
                p.num_role = NumRole::None;
                p.num_restart = kind == Kind::Block;
            }
            p.kind = kind;
            if kind.is_heading() {
                if p.id.is_none() {
                    p.id = Some(new_heading_id());
                }
            } else {
                p.id = None;
            }
            if kind != Kind::Normal {
                p.indent = 0;
            }
            p.normalize();
        }
    }

    /// The card heading (Tag / Analytic) each paragraph in `[a, b]` belongs
    /// to, deduplicated, in order.
    pub fn cards_in(&self, a: usize, b: usize) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        for i in a..=b.min(self.paras.len() - 1) {
            let mut j = i;
            let head = loop {
                match self.paras[j].kind {
                    Kind::Tag | Kind::Analytic => break Some(j),
                    Kind::Normal | Kind::Undertag | Kind::Raw if j > 0 => j -= 1,
                    _ => break None,
                }
            };
            if let Some(h) = head {
                if !out.contains(&h) {
                    out.push(h);
                }
            }
        }
        out
    }

    /// Start of the word containing / before `p` (for Ctrl+Left).
    pub fn word_left(&self, p: Pos) -> Pos {
        if p.offset == 0 {
            return if p.para == 0 { p } else { Pos::new(p.para - 1, self.paras[p.para - 1].len()) };
        }
        let chars: Vec<char> = self.paras[p.para].text().chars().collect();
        let mut i = p.offset;
        while i > 0 && !chars[i - 1].is_alphanumeric() {
            i -= 1;
        }
        while i > 0 && chars[i - 1].is_alphanumeric() {
            i -= 1;
        }
        Pos::new(p.para, i)
    }

    /// End of the word after `p` (for Ctrl+Right).
    pub fn word_right(&self, p: Pos) -> Pos {
        let len = self.paras[p.para].len();
        if p.offset >= len {
            return if p.para + 1 >= self.paras.len() { p } else { Pos::new(p.para + 1, 0) };
        }
        let chars: Vec<char> = self.paras[p.para].text().chars().collect();
        let mut i = p.offset;
        while i < len && !chars[i].is_alphanumeric() {
            i += 1;
        }
        while i < len && chars[i].is_alphanumeric() {
            i += 1;
        }
        Pos::new(p.para, i)
    }

    /// The word around `p` (double-click).
    pub fn word_at(&self, p: Pos) -> (Pos, Pos) {
        let chars: Vec<char> = self.paras[p.para].text().chars().collect();
        let mut a = p.offset.min(chars.len());
        let mut b = a;
        while a > 0 && chars[a - 1].is_alphanumeric() {
            a -= 1;
        }
        while b < chars.len() && chars[b].is_alphanumeric() {
            b += 1;
        }
        (Pos::new(p.para, a), Pos::new(p.para, b))
    }
}

/// Word's red for reading-position markers.
impl Doc {
    fn card_has_marker(&self, h: usize) -> bool {
        self.card_range(h).any(|i| self.paras[i].runs.iter().any(is_marker_run))
    }

    /// Mark Card (`buildMarkCardsTransaction`): Tag cards only. When every
    /// card already has a marker, unmark them all; otherwise add `label` at
    /// the end of each unmarked card's last body paragraph (else its last
    /// cite paragraph, else a new body paragraph). False when no card.
    pub fn mark_cards(&mut self, heads: &[usize], label: &str) -> bool {
        let heads: Vec<usize> = heads.iter().copied().filter(|&h| self.paras[h].kind == Kind::Tag).collect();
        if heads.is_empty() {
            return false;
        }
        let unmark = heads.iter().all(|&h| self.card_has_marker(h));
        let marks = Marks { color: Some(READING_MARKER_COLOR.into()), ..Default::default() };
        for &h in heads.iter().rev() {
            let range = self.card_range(h);
            if unmark {
                for i in range.rev() {
                    let p = &mut self.paras[i];
                    if p.runs.iter().any(is_marker_run) {
                        p.runs.retain(|r| !is_marker_run(r));
                        p.normalize();
                    }
                }
                continue;
            }
            if self.card_has_marker(h) {
                continue;
            }
            let body = range.clone().filter(|&i| self.paras[i].kind == Kind::Normal && !self.paras[i].has_cite()).last();
            let cite = range.clone().filter(|&i| self.paras[i].kind == Kind::Normal && self.paras[i].has_cite()).last();
            match body.or(cite) {
                Some(i) => {
                    let p = &mut self.paras[i];
                    p.runs.push(Run::new(label, marks.clone()));
                    p.normalize();
                }
                None => {
                    let mut p = Para::new(Kind::Normal, vec![Run::new(label, marks.clone())]);
                    p.zone = self.paras[h].zone;
                    self.paras.insert(range.end, p);
                }
            }
        }
        true
    }

    /// Marked cards' labels by heading index (`computeMarkInfo`).
    pub fn marked_cards(&self) -> Vec<(usize, String)> {
        let mut out = Vec::new();
        for (h, p) in self.paras.iter().enumerate() {
            if p.kind != Kind::Tag {
                continue;
            }
            if let Some(r) = self.card_range(h).flat_map(|i| self.paras[i].runs.iter()).find(|r| is_marker_run(r)) {
                out.push((h, r.text.clone()));
            }
        }
        out
    }
}

#[cfg(test)]
mod mark_tests {
    use super::*;

    #[test]
    fn mark_and_unmark_cards() {
        let cite = Marks { evidence: Some(Evidence::Cite), ..Default::default() };
        let mut d = Doc::new(vec![
            Para::text_para(Kind::Tag, "A"),
            Para::new(Kind::Normal, vec![Run::new("Smith 24", cite)]),
            Para::text_para(Kind::Normal, "body"),
            Para::text_para(Kind::Tag, "B"),
            Para::text_para(Kind::Analytic, "C"),
        ]);
        assert!(d.mark_cards(&[0, 3], "Marked 7:32"));
        assert_eq!(d.paras[2].text(), "bodyMarked 7:32");
        assert_eq!(d.paras[4].text(), "Marked 7:32", "a card with no body gets a new paragraph");
        assert_eq!(d.marked_cards().len(), 2);
        assert!(d.mark_cards(&[0, 3], "Marked 7:33"));
        assert!(d.marked_cards().is_empty());
        assert!(!d.mark_cards(&[5], "x"), "analytics aren't marked");
    }
}

pub const READING_MARKER_COLOR: &str = "FF0000";

/// A run is a reading marker when it's red and reads `Marked h:mm` or
/// `Marked at m:ss` (`READING_MARKER_TEXT_RE`).
impl Doc {
    /// Body text after a reading marker, per card (`computeUnreadDecorations`
    /// for `markUnreadAfterMarker`): in each card or analytic unit, every
    /// text run of its body paragraphs and undertags after the first marker
    /// (a marker in the tag or cite counts too). Tags and cites aren't
    /// reddened; a marker never reaches the next card.
    pub fn unread_ranges(&self) -> Vec<(Pos, Pos)> {
        let mut out = Vec::new();
        let mut i = 0;
        while i < self.paras.len() {
            if !matches!(self.paras[i].kind, Kind::Tag | Kind::Analytic) {
                i += 1;
                continue;
            }
            let card = self.card_range(i);
            let mut seen = false;
            for k in card.clone() {
                let p = &self.paras[k];
                let body = (p.kind == Kind::Normal && !p.has_cite()) || p.kind == Kind::Undertag;
                let mut at = 0;
                for r in &p.runs {
                    let n = r.text.chars().count();
                    if is_marker_run(r) {
                        seen = true;
                    } else if seen && body && r.image.is_none() && r.note.is_none() && n > 0 {
                        out.push((Pos::new(k, at), Pos::new(k, at + n)));
                    }
                    at += n;
                }
            }
            i = card.end;
        }
        out
    }

    /// `bakeUnreadRed`: that text in real red (`READING_MARKER_COLOR`), for
    /// copies saved for others to read in Word.
    pub fn bake_unread_red(&mut self) {
        for (a, b) in self.unread_ranges() {
            self.apply_marks(a, b, |m| m.color = Some("FF0000".into()));
        }
    }
}

pub fn is_marker_run(r: &Run) -> bool {
    r.marks.color.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(READING_MARKER_COLOR)) && is_marker_text(&r.text)
}

pub fn is_marker_text(t: &str) -> bool {
    let Some(rest) = t.strip_prefix("Marked ") else { return false };
    let rest = rest.strip_prefix("at ").unwrap_or(rest);
    let Some((h, m)) = rest.split_once(':') else { return false };
    (1..=2).contains(&h.len()) && h.chars().all(|c| c.is_ascii_digit()) && m.len() == 2 && m.chars().all(|c| c.is_ascii_digit())
}

fn marker_run_at(p: &Para, offset: usize) -> Option<(usize, usize)> {
    let mut off = 0;
    for r in &p.runs {
        let n = r.text.chars().count();
        if offset >= off && offset <= off + n && is_marker_run(r) {
            return Some((off, off + n));
        }
        off += n;
    }
    None
}

/// Verbatim "Clear" (F12): strip direct formatting and named styles,
/// optionally keeping highlighting.
pub fn clear_marks(m: &mut Marks, keep_highlight: bool) {
    let hl = m.highlight.take();
    let link = m.link.take();
    *m = Marks::default();
    m.link = link;
    if keep_highlight {
        m.highlight = hl;
    }
}

#[cfg(test)]
mod insert_slot_tests {
    use super::*;

    fn doc() -> Doc {
        Doc::new(vec![
            // ProseMirror positions: slot (before the card) / text start.
            Para::text_para(Kind::Block, "Block"),                  // 0: 0 / 0
            Para::text_para(Kind::Tag, "Card A"),                   // 1: 7 / 8
            Para::text_para(Kind::Normal, "body of A"),             // 2: 16
            Para::text_para(Kind::Tag, "Card B"),                   // 3: 28 / 29
            Para::text_para(Kind::Normal, "body of B that is long"), // 4: 37, end 62
        ])
    }

    #[test]
    fn a_card_snaps_to_the_nearest_card_boundary() {
        let d = doc();
        let card = [Para::text_para(Kind::Tag, "New"), Para::text_para(Kind::Normal, "x")];
        // Start of A's body (17): before A (7) is nearer than before B (28).
        assert_eq!(d.insert_slot(Pos::new(2, 0), &card, false), Some(1));
        // One character in (18): before B by a hair (10 against 11).
        assert_eq!(d.insert_slot(Pos::new(2, 1), &card, false), Some(3));
        // Late in A's body: before B.
        assert_eq!(d.insert_slot(Pos::new(2, 9), &card, false), Some(3));
        // End of B's long body: the end of the document.
        assert_eq!(d.insert_slot(Pos::new(4, 20), &card, false), Some(5));
        // Forward: never above the caret.
        assert_eq!(d.insert_slot(Pos::new(2, 0), &card, true), Some(3));
    }

    #[test]
    fn a_block_only_lands_at_block_level_boundaries() {
        let d = doc();
        let block = [Para::text_para(Kind::Block, "New block")];
        // Card boundaries don't count for a block: the start of the old block
        // (0) or the end (62); from A's body the start is nearer.
        assert_eq!(d.insert_slot(Pos::new(2, 0), &block, false), Some(0));
        assert_eq!(d.insert_slot(Pos::new(4, 10), &block, false), Some(5));
    }

    #[test]
    fn card_content_goes_to_the_nearer_paragraph_edge() {
        let d = doc();
        let body = [Para::text_para(Kind::Normal, "one"), Para::text_para(Kind::Normal, "two")];
        assert_eq!(d.insert_slot(Pos::new(2, 2), &body, false), Some(2));
        assert_eq!(d.insert_slot(Pos::new(2, 8), &body, false), Some(3));
        // Never before a card's tag.
        assert_eq!(d.insert_slot(Pos::new(1, 0), &body, false), Some(2));
        // A lone body paragraph stays inline at the caret.
        assert_eq!(d.insert_slot(Pos::new(2, 2), &body[..1], false), None);
    }

    #[test]
    fn inserting_at_a_slot_keeps_the_card_whole() {
        let mut d = doc();
        let card = [Para::text_para(Kind::Tag, "New"), Para::text_para(Kind::Normal, "x")];
        let i = d.insert_slot(Pos::new(2, 0), &card, false).unwrap();
        d.insert_blocks_before(i, &card);
        let texts: Vec<String> = d.paras.iter().map(|p| p.text()).collect();
        assert_eq!(texts, ["Block", "New", "x", "Card A", "body of A", "Card B", "body of B that is long"]);
    }
}

#[cfg(test)]
mod unread_tests {
    use super::*;

    #[test]
    fn red_after_the_marker_bounded_by_the_card() {
        let marker = Run::new("Marked 1:23", Marks { color: Some("FF0000".into()), ..Default::default() });
        let mut doc = Doc::new(vec![
            Para::text_para(Kind::Tag, "Tag one"),
            Para::new(Kind::Normal, vec![Run::new("Smith 24", Marks { evidence: Some(Evidence::Cite), ..Default::default() })]),
            Para::new(Kind::Normal, vec![Run::plain("read part "), marker, Run::plain(" unread part")]),
            Para::text_para(Kind::Normal, "next paragraph unread"),
            Para::text_para(Kind::Undertag, "undertag unread"),
            Para::text_para(Kind::Tag, "Tag two"),
            Para::text_para(Kind::Normal, "other card untouched"),
        ]);
        let r = doc.unread_ranges();
        assert_eq!(r, vec![(Pos::new(2, 21), Pos::new(2, 33)), (Pos::new(3, 0), Pos::new(3, 21)), (Pos::new(4, 0), Pos::new(4, 15))]);
        doc.bake_unread_red();
        assert_eq!(doc.paras[3].runs[0].marks.color.as_deref(), Some("FF0000"));
        assert_eq!(doc.paras[2].runs[0].marks.color, None, "before the marker stays");
        assert_eq!(doc.paras[6].runs[0].marks.color, None, "the next card stays");
    }
}

/// Case-insensitive, numeric-aware ("Card 2" before "Card 10") comparison, the
/// way the desktop's `Intl.Collator(numeric, base)` orders heading text.
pub fn natural_cmp(a: &str, b: &str) -> std::cmp::Ordering {
    let (a, b) = (a.trim().to_lowercase(), b.trim().to_lowercase());
    let (mut x, mut y) = (a.chars().peekable(), b.chars().peekable());
    loop {
        match (x.peek().copied(), y.peek().copied()) {
            (None, None) => return std::cmp::Ordering::Equal,
            (None, _) => return std::cmp::Ordering::Less,
            (_, None) => return std::cmp::Ordering::Greater,
            (Some(p), Some(q)) if p.is_ascii_digit() && q.is_ascii_digit() => {
                let mut n1 = String::new();
                while let Some(c) = x.peek().copied().filter(char::is_ascii_digit) {
                    n1.push(c);
                    x.next();
                }
                let mut n2 = String::new();
                while let Some(c) = y.peek().copied().filter(char::is_ascii_digit) {
                    n2.push(c);
                    y.next();
                }
                let (t1, t2) = (n1.trim_start_matches('0'), n2.trim_start_matches('0'));
                let o = t1.len().cmp(&t2.len()).then(t1.cmp(t2));
                if o != std::cmp::Ordering::Equal {
                    return o;
                }
            }
            (Some(p), Some(q)) => {
                if p != q {
                    return p.cmp(&q);
                }
                x.next();
                y.next();
            }
        }
    }
}

#[cfg(test)]
mod map_tests {
    use super::*;

    /// `flipQuoteDirection`'s table: each curly quote to its opposite.
    fn flip(c: char) -> Option<char> {
        match c {
            '\u{2018}' => Some('\u{2019}'),
            '\u{2019}' => Some('\u{2018}'),
            '\u{201C}' => Some('\u{201D}'),
            '\u{201D}' => Some('\u{201C}'),
            _ => None,
        }
    }

    #[test]
    fn map_chars_flips_only_inside_the_range_and_is_an_involution() {
        let mut d = Doc::new(vec![Para::text_para(Kind::Normal, "\u{2019}tis \u{201C}x\u{201D} ok")]);
        assert!(d.map_chars(Pos::new(0, 0), Pos::new(0, 5), flip));
        assert_eq!(d.paras[0].text(), "\u{2018}tis \u{201C}x\u{201D} ok", "only the first five chars");
        assert!(d.map_chars(Pos::new(0, 0), Pos::new(0, 5), flip));
        assert_eq!(d.paras[0].text(), "\u{2019}tis \u{201C}x\u{201D} ok");
        assert!(!d.map_chars(Pos::new(0, 10), Pos::new(0, 13), flip), "no quotes there");
    }

    #[test]
    fn alphabetize_sorts_selected_sections_into_their_own_slots() {
        let mut d = Doc::new(vec![
            Para::text_para(Kind::Block, "Card 10"),
            Para::text_para(Kind::Normal, "ten"),
            Para::text_para(Kind::Block, "Stay put"),
            Para::text_para(Kind::Block, "card 2"),
            Para::text_para(Kind::Normal, "two"),
            Para::text_para(Kind::Block, "Apple"),
            Para::text_para(Kind::Normal, "a"),
        ]);
        assert!(d.alphabetize_sections(&[0, 3, 5]));
        let t: Vec<String> = d.paras.iter().map(|p| p.text()).collect();
        assert_eq!(t, ["Apple", "a", "Stay put", "card 2", "two", "Card 10", "ten"], "slots 0,3,5 refilled in order; the unselected one stays");
        assert!(!d.alphabetize_sections(&[0, 3, 5]), "already in order");
        assert!(!d.alphabetize_sections(&[0]), "needs two");
    }

    #[test]
    fn apply_marks_kind_sees_each_runs_paragraph_kind() {
        let mut d = Doc::new(vec![Para::text_para(Kind::Hat, "hat"), Para::text_para(Kind::Normal, "body")]);
        d.apply_marks_kind(Pos::new(0, 0), Pos::new(1, 4), |k, m| m.size = Some(if k == Kind::Hat { 44 } else { 22 }));
        assert_eq!(d.paras[0].runs[0].marks.size, Some(44));
        assert_eq!(d.paras[1].runs[0].marks.size, Some(22));
    }
}

#[cfg(test)]
mod range_tests {
    use super::*;

    fn doc() -> Doc {
        Doc::new(["A", "a", "B", "b", "C", "c"].iter().map(|t| Para::text_para(if t.chars().all(char::is_uppercase) { Kind::Tag } else { Kind::Normal }, t)).collect())
    }

    fn text(d: &Doc) -> String {
        d.paras.iter().map(|p| p.text()).collect()
    }

    #[test]
    fn several_ranges_move_together_and_keep_their_order() {
        let mut d = doc();
        assert_eq!(d.move_ranges(&[0..2, 4..6], 4), Some(2));
        assert_eq!(text(&d), "BbAaCc");
        assert_eq!(d.move_ranges(&[4..6], 0), Some(0));
        assert_eq!(text(&d), "CcBbAa");
        assert_eq!(d.move_ranges(&[0..2], 1), None, "into itself");
        assert_eq!(d.move_ranges(&[0..2], 2), None, "where it is already");
        assert_eq!(text(&d), "CcBbAa");
    }

    #[test]
    fn a_copy_leaves_the_original_and_gets_ids_of_its_own() {
        let mut d = doc();
        d.paras[0].id = Some(new_heading_id());
        assert_eq!(d.copy_ranges(&[0..2], 6), Some(6));
        assert_eq!(text(&d), "AaBbCcAa");
        assert!(d.paras[6].id.is_some() && d.paras[6].id != d.paras[0].id);
    }
}
