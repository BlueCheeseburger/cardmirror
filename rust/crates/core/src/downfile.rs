//! Downfile: what a canon file has that your copy does not, and the other
//! way round, by structure rather than by line (`downfile-diff.ts`), and
//! applying one difference to your copy (`downfile-apply.ts`).
//!
//! Each document is read as headings (pocket / hat / block), cards,
//! analytics and loose paragraphs or tables. They are paired by permanent
//! id, then by tag and cite, then by cite and body, then by whole text, and
//! never on a guess. It is a two-way compare with no memory: it can't tell
//! "the canon added this" from "you deleted it".

use std::collections::{HashMap, HashSet};
use std::hash::{Hash, Hasher};
use std::ops::Range;

use crate::edit::Pos;
use crate::model::{new_heading_id, Doc, Kind, Para, Run};

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum ItemKind {
    Pocket,
    Hat,
    Block,
    Card,
    Analytic,
    Loose,
}

#[derive(Clone, Debug)]
pub struct Item {
    /// The paragraphs it is made of.
    pub paras: Range<usize>,
    pub kind: ItemKind,
    /// Outline depth: pocket 1, hat 2, block 3, everything else 4.
    pub level: u8,
    pub id: Option<String>,
    /// The heading or tag line, as written (for labels).
    pub title: String,
    title_key: String,
    cite_key: String,
    body_key: String,
    text_key: u64,
    format: u64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash, PartialOrd, Ord)]
pub enum ChangeKind {
    Added,
    Changed,
    Moved,
    Format,
    Removed,
}

/// Every kind, in the order counts and dots are listed.
pub const KINDS: [ChangeKind; 5] = [ChangeKind::Added, ChangeKind::Changed, ChangeKind::Moved, ChangeKind::Format, ChangeKind::Removed];

#[derive(Clone, Debug, PartialEq)]
pub struct Change {
    pub kind: ChangeKind,
    /// Stable across comparisons while the content it describes is the same.
    pub key: String,
    /// Canon items involved, in order.
    pub from: Vec<usize>,
    /// Your items involved, in order.
    pub to: Vec<usize>,
    /// For added and moved: the item of yours to place the content after;
    /// None for the start of the document.
    pub after: Option<usize>,
    pub label: String,
}

#[derive(Clone, Debug, Default)]
pub struct Diff {
    pub from: Vec<Item>,
    pub to: Vec<Item>,
    pub partner_of_from: Vec<Option<usize>>,
    pub partner_of_to: Vec<Option<usize>>,
    pub changes: Vec<Change>,
}

/// Words only: one space between them, curly quotes folded, case kept.
pub fn normalize(text: &str) -> String {
    let folded: String = text
        .chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{201a}' | '\u{201b}' => '\'',
            '\u{201c}' | '\u{201d}' | '\u{201e}' | '\u{201f}' => '"',
            c => c,
        })
        .collect();
    folded.split_whitespace().collect::<Vec<_>>().join(" ")
}

fn hash_of(v: impl Hash) -> u64 {
    let mut h = std::collections::hash_map::DefaultHasher::new();
    v.hash(&mut h);
    h.finish()
}

/// A fingerprint of the formatting: the look of each stretch of text and how
/// long it is, however it was split. Spaces don't count.
fn format_of(paras: &[Para]) -> u64 {
    let mut spans: Vec<(u64, usize)> = Vec::new();
    for p in paras {
        p.each_run(|r: &Run| {
            let n = r.text.chars().filter(|c| !c.is_whitespace()).count();
            if n == 0 || r.is_atom() {
                return;
            }
            let m = &r.marks;
            let look = hash_of((m.evidence, m.underline_direct, m.bold, m.bold_off, m.italic, m.strike, &m.highlight, &m.shading, &m.color, m.size));
            match spans.last_mut() {
                Some(s) if s.0 == look => s.1 += n,
                _ => spans.push((look, n)),
            }
        });
    }
    hash_of(spans)
}

fn text_of(p: &Para) -> String {
    if p.kind == Kind::Raw {
        p.table_read_text()
    } else {
        p.runs.iter().filter(|r| !r.is_atom()).map(|r| r.text.as_str()).collect()
    }
}

/// The document's items, in order. Empty paragraphs are not items.
pub fn items(doc: &Doc) -> Vec<Item> {
    let mut out = Vec::new();
    let mut i = 0;
    while i < doc.paras.len() {
        let p = &doc.paras[i];
        let (kind, level) = match p.kind {
            Kind::Pocket => (ItemKind::Pocket, 1),
            Kind::Hat => (ItemKind::Hat, 2),
            Kind::Block => (ItemKind::Block, 3),
            Kind::Tag => (ItemKind::Card, 4),
            Kind::Analytic => (ItemKind::Analytic, 4),
            _ => (ItemKind::Loose, 4),
        };
        let paras = if matches!(kind, ItemKind::Card | ItemKind::Analytic) { doc.card_range(i) } else { i..i + 1 };
        i = paras.end;
        let (mut title, mut cite, mut body) = (String::new(), String::new(), String::new());
        if kind == ItemKind::Loose {
            body = text_of(p);
        } else {
            title = text_of(p);
            for q in &doc.paras[paras.start + 1..paras.end] {
                let s = if q.has_cite() { &mut cite } else { &mut body };
                s.push(' ');
                s.push_str(&text_of(q));
            }
        }
        let (title_key, cite_key, body_key) = (normalize(&title), normalize(&cite), normalize(&body));
        if kind == ItemKind::Loose && body_key.is_empty() && p.kind != Kind::Raw {
            continue;
        }
        out.push(Item {
            kind,
            level,
            id: p.id.clone().filter(|id| kind != ItemKind::Loose && !id.is_empty()),
            title: if kind == ItemKind::Loose { body_key.chars().take(80).collect() } else { title.trim().to_string() },
            text_key: hash_of((&title_key, &cite_key, &body_key)),
            format: format_of(&doc.paras[paras.clone()]),
            paras,
            title_key,
            cite_key,
            body_key,
        });
    }
    out
}

/// Pair items whose key is equal, first with first, among those not yet
/// paired. No key pairs nothing.
fn pair_by<K: Hash + Eq>(from: &[Item], to: &[Item], pf: &mut [Option<usize>], pt: &mut [Option<usize>], key: impl Fn(&Item) -> Option<K>) {
    let mut waiting: HashMap<K, std::collections::VecDeque<usize>> = HashMap::new();
    for (i, it) in to.iter().enumerate().filter(|(i, _)| pt[*i].is_none()) {
        if let Some(k) = key(it) {
            waiting.entry(k).or_default().push_back(i);
        }
    }
    for (i, it) in from.iter().enumerate() {
        if pf[i].is_some() {
            continue;
        }
        if let Some(j) = key(it).and_then(|k| waiting.get_mut(&k)?.pop_front()) {
            pf[i] = Some(j);
            pt[j] = Some(i);
        }
    }
}

/// Indexes into `seq` of one longest strictly increasing run.
fn longest_increasing(seq: &[usize]) -> HashSet<usize> {
    let mut tails: Vec<usize> = Vec::new();
    let mut prev = vec![None; seq.len()];
    for i in 0..seq.len() {
        let lo = tails.partition_point(|&t| seq[t] < seq[i]);
        prev[i] = lo.checked_sub(1).map(|l| tails[l]);
        if lo == tails.len() {
            tails.push(i);
        } else {
            tails[lo] = i;
        }
    }
    let mut keep = HashSet::new();
    let mut k = tails.last().copied();
    while let Some(i) = k {
        keep.insert(i);
        k = prev[i];
    }
    keep
}

pub fn diff_items(from: Vec<Item>, to: Vec<Item>) -> Diff {
    let mut pf = vec![None; from.len()];
    let mut pt = vec![None; to.len()];
    let card = |it: &Item| matches!(it.kind, ItemKind::Card | ItemKind::Analytic);
    pair_by(&from, &to, &mut pf, &mut pt, |it| it.id.clone());
    pair_by(&from, &to, &mut pf, &mut pt, |it| (it.kind != ItemKind::Loose && !it.title_key.is_empty()).then(|| (it.kind, it.title_key.clone(), it.cite_key.clone())));
    pair_by(&from, &to, &mut pf, &mut pt, |it| (card(it) && !it.body_key.is_empty()).then(|| (it.kind, it.cite_key.clone(), it.body_key.clone())));
    pair_by(&from, &to, &mut pf, &mut pt, |it| (!it.title_key.is_empty() || !it.body_key.is_empty()).then_some((it.kind, it.text_key)));

    // Pairs in canon order; those on the longest in-order run are in place.
    let paired: Vec<usize> = (0..from.len()).filter(|i| pf[*i].is_some()).collect();
    let in_order = longest_increasing(&paired.iter().map(|i| pf[*i].unwrap()).collect::<Vec<_>>());
    let in_place: HashSet<usize> = paired.iter().enumerate().filter(|(at, _)| in_order.contains(at)).map(|(_, i)| *i).collect();
    // Your item to place canon content after: the partner of the nearest
    // earlier canon item that has one.
    let anchor = |at: usize| (0..at).rev().find_map(|i| pf[i]);
    let label = |it: &Item| Some(if it.title.is_empty() { it.body_key.chars().take(80).collect() } else { it.title.clone() }).filter(|s| !s.is_empty()).unwrap_or_else(|| "(untitled)".into());
    let name = |it: &Item| it.id.clone().unwrap_or_else(|| format!("{:x}", it.text_key));
    let run_key = |what: &str, all: &[Item], run: &[usize]| format!("{what}:{}", run.iter().map(|r| name(&all[*r])).collect::<Vec<_>>().join(","));

    let mut changes = Vec::new();
    let mut i = 0;
    while i < from.len() {
        let mut run = vec![i];
        if pf[i].is_none() {
            while i + 1 < from.len() && pf[i + 1].is_none() {
                i += 1;
                run.push(i);
            }
            changes.push(Change { kind: ChangeKind::Added, key: run_key("added", &from, &run), to: Vec::new(), after: anchor(run[0]), label: label(&from[run[0]]), from: run });
        } else if !in_place.contains(&i) {
            // Pairs that sit somewhere else in your copy, still together
            // and in the same order.
            while i + 1 < from.len() && !in_place.contains(&(i + 1)) && pf[i + 1] == pf[i].map(|p: usize| p + 1) {
                i += 1;
                run.push(i);
            }
            changes.push(Change { kind: ChangeKind::Moved, key: run_key("moved", &from, &run), to: run.iter().map(|r| pf[*r].unwrap()).collect(), after: anchor(run[0]), label: label(&from[run[0]]), from: run });
        }
        i += 1;
    }
    for (i, a) in from.iter().enumerate() {
        let Some(p) = pf[i] else { continue };
        let b = &to[p];
        let id = a.id.as_deref().unwrap_or("");
        let (kind, key) = if a.text_key != b.text_key {
            (ChangeKind::Changed, format!("changed:{id}:{:x}:{:x}", a.text_key, b.text_key))
        } else if a.format != b.format {
            (ChangeKind::Format, format!("format:{id}:{:x}:{:x}:{:x}", a.text_key, a.format, b.format))
        } else {
            continue;
        };
        changes.push(Change { kind, key, from: vec![i], to: vec![p], after: None, label: label(a) });
    }
    let mut j = 0;
    while j < to.len() {
        if pt[j].is_none() {
            let mut run = vec![j];
            while j + 1 < to.len() && pt[j + 1].is_none() {
                j += 1;
                run.push(j);
            }
            changes.push(Change { kind: ChangeKind::Removed, key: run_key("removed", &to, &run), from: Vec::new(), after: None, label: label(&to[run[0]]), to: run });
        }
        j += 1;
    }
    Diff { from, to, partner_of_from: pf, partner_of_to: pt, changes }
}

/// Apply `change` to `mine`, or None when it no longer fits. `keep_both`: a
/// changed card's canon version goes after yours instead of replacing it.
///
/// Canon content keeps its permanent ids, so the next comparison pairs it by
/// id. With `keep_both` the id stays with the canon's version and yours gets
/// a new one: yours then shows as only in your copy.
pub fn accept(mine: &Doc, canon: &Doc, diff: &Diff, change: &Change, keep_both: bool) -> Option<Vec<Para>> {
    let mut paras = mine.paras.clone();
    let after = |c: &Change| c.after.map_or(0, |a| diff.to[a].paras.end);
    let whole = |all: &[Item], run: &[usize]| Some(all.get(*run.first()?)?.paras.start..all.get(*run.last()?)?.paras.end);
    // Comments, linked copies and live views stay with the file they are in.
    let content = || -> Vec<Para> {
        change
            .from
            .iter()
            .flat_map(|i| canon.paras[diff.from[*i].paras.clone()].iter().cloned())
            .map(|mut p| {
                p.zone = None;
                for r in &mut p.runs {
                    r.marks.comments.clear();
                }
                p.touch();
                p
            })
            .collect()
    };
    let fits = |r: &Range<usize>| r.end <= mine.paras.len();
    match change.kind {
        ChangeKind::Added => {
            let at = after(change);
            if at > paras.len() {
                return None;
            }
            paras.splice(at..at, content());
        }
        ChangeKind::Removed => {
            paras.drain(whole(&diff.to, &change.to).filter(fits)?);
        }
        ChangeKind::Changed | ChangeKind::Format => {
            let r = whole(&diff.to, &change.to).filter(fits)?;
            if keep_both {
                if let Some(p) = paras.get_mut(r.start).filter(|p| p.id.is_some()) {
                    p.id = Some(new_heading_id());
                    p.touch();
                }
                paras.splice(r.end..r.end, content());
            } else {
                paras.splice(r, content());
            }
        }
        ChangeKind::Moved => {
            let r = whole(&diff.to, &change.to).filter(fits)?;
            let at = after(change);
            if at > r.start && at < r.end {
                return None;
            }
            let moved: Vec<Para> = paras.drain(r.clone()).collect();
            let at = if at >= r.end { at - r.len() } else { at };
            paras.splice(at..at, moved);
        }
    }
    let mut d = Doc::new(paras);
    d.ensure_nonempty();
    (d.paras != mine.paras).then_some(d.paras)
}

/// A word of a paragraph, with its characters' place in it.
struct Word {
    text: String,
    para: usize,
    chars: Range<usize>,
}

fn words(doc: &Doc, paras: Range<usize>) -> Vec<Word> {
    let mut out: Vec<Word> = Vec::new();
    for k in paras.filter(|k| doc.paras[*k].kind != Kind::Raw) {
        let mut open = false;
        for (c, ch) in doc.paras[k].text().chars().enumerate() {
            if ch.is_whitespace() {
                open = false;
                continue;
            }
            if !open {
                out.push(Word { text: String::new(), para: k, chars: c..c });
            }
            open = true;
            let w = out.last_mut().unwrap();
            w.text.push(ch);
            w.chars.end = c + 1;
        }
    }
    for w in &mut out {
        w.text = normalize(&w.text);
    }
    out
}

/// Stretches of text, each within one paragraph.
pub type Ranges = Vec<(Pos, Pos)>;

const WORD_DIFF_CELLS: usize = 4_000_000;

/// Which words differ between a canon item and yours: the canon's that yours
/// lacks, and yours that the canon lacks. A pair too large to compare word by
/// word is reported whole.
pub fn word_diff(canon: &Doc, a: Range<usize>, mine: &Doc, b: Range<usize>) -> (Ranges, Ranges) {
    let (a, b) = (words(canon, a), words(mine, b));
    let start = a.iter().zip(&b).take_while(|(x, y)| x.text == y.text).count();
    let tail = a[start..].iter().rev().zip(b[start..].iter().rev()).take_while(|(x, y)| x.text == y.text).count();
    let (a, b) = (&a[start..a.len() - tail], &b[start..b.len() - tail]);
    // Neighbouring words join into one range, across the space between.
    let join = |ws: &[Word], only: &[bool]| {
        let mut out: Ranges = Vec::new();
        for (i, w) in ws.iter().enumerate().filter(|(i, _)| only[*i]) {
            let end = Pos::new(w.para, w.chars.end);
            match out.last_mut() {
                Some(l) if i > 0 && only[i - 1] && l.1.para == w.para => l.1 = end,
                _ => out.push((Pos::new(w.para, w.chars.start), end)),
            }
        }
        out
    };
    let (n, m) = (a.len(), b.len());
    let (mut only_a, mut only_b) = (vec![true; n], vec![true; m]);
    if n > 0 && m > 0 && n * m <= WORD_DIFF_CELLS {
        // Longest common subsequence over the differing middle.
        let w = m + 1;
        let mut t = vec![0u32; (n + 1) * w];
        for i in (0..n).rev() {
            for j in (0..m).rev() {
                t[i * w + j] = if a[i].text == b[j].text { t[(i + 1) * w + j + 1] + 1 } else { t[(i + 1) * w + j].max(t[i * w + j + 1]) };
            }
        }
        let (mut i, mut j) = (0, 0);
        while i < n && j < m {
            if a[i].text == b[j].text {
                (only_a[i], only_b[j]) = (false, false);
                i += 1;
                j += 1;
            } else if t[(i + 1) * w + j] >= t[i * w + j + 1] {
                i += 1;
            } else {
                j += 1;
            }
        }
    }
    (join(a, &only_a), join(b, &only_b))
}

/// What an outline row shows (`downfile-nav.ts`): how its own item differs,
/// and how many differences of each kind (as in [`KINDS`]) its section holds.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct RowMark {
    pub own: Option<ChangeKind>,
    pub inside: [usize; 5],
}

/// One side's outline marks, by the paragraph of the row's heading.
pub fn nav_marks<'a>(diff: &Diff, shown: impl Iterator<Item = &'a Change>, canon: bool) -> HashMap<usize, RowMark> {
    let all = if canon { &diff.from } else { &diff.to };
    let mut at: HashMap<usize, Vec<ChangeKind>> = HashMap::new();
    // Differences with no item on this side, counted where they would land.
    let mut landing: HashMap<Option<usize>, usize> = HashMap::new();
    for c in shown {
        let own = if canon { &c.from } else { &c.to };
        for i in own {
            at.entry(*i).or_default().push(c.kind);
        }
        if own.is_empty() && !canon && c.kind == ChangeKind::Added {
            *landing.entry(c.after).or_default() += 1;
        }
    }
    let mut out: HashMap<usize, RowMark> = HashMap::new();
    if let (Some(n), Some(first)) = (landing.get(&None), all.first()) {
        out.entry(first.paras.start).or_default().inside[0] += n;
    }
    // Open headings above the current item, innermost last.
    let mut open: Vec<usize> = Vec::new();
    for (i, it) in all.iter().enumerate() {
        if it.level <= 3 {
            while open.last().is_some_and(|o| all[*o].level >= it.level) {
                open.pop();
            }
        }
        if let Some(kinds) = at.get(&i) {
            out.entry(it.paras.start).or_default().own = kinds.iter().min().copied();
            for o in &open {
                for k in kinds {
                    out.entry(all[*o].paras.start).or_default().inside[*k as usize] += 1;
                }
            }
        }
        if it.level <= 3 {
            open.push(i);
        }
        if let Some(n) = landing.get(&Some(i)) {
            for o in &open {
                out.entry(all[*o].paras.start).or_default().inside[0] += n;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Evidence, Marks};
    use ChangeKind::*;

    fn cite(t: &str) -> Para {
        Para::new(Kind::Normal, vec![Run::new(t, Marks { evidence: Some(Evidence::Cite), ..Default::default() })])
    }
    /// Hat, block, then cards by (tag, cite, body), as a .docx reads: no ids.
    fn doc(cards: &[(&str, &str, &str)]) -> Doc {
        let mut v = vec![Para::text_para(Kind::Hat, "Case"), Para::text_para(Kind::Block, "Advantage One")];
        for (t, c, b) in cards {
            v.extend([Para::text_para(Kind::Tag, t), cite(c), Para::text_para(Kind::Normal, b)]);
        }
        v.iter_mut().for_each(|p| p.id = None);
        Doc::new(v)
    }
    fn diff(a: &Doc, b: &Doc) -> Diff {
        diff_items(items(a), items(b))
    }
    fn kinds(d: &Diff) -> Vec<ChangeKind> {
        d.changes.iter().map(|c| c.kind).collect()
    }
    const A: (&str, &str, &str) = ("Growth is good", "Lee 24", "growth helps the poor");
    const B: (&str, &str, &str) = ("Jobs matter", "Kim 23", "jobs fund schools");
    const C: (&str, &str, &str) = ("Trade works", "Ali 22", "trade lowers prices");

    #[test]
    fn finds_new_changed_moved_formatting_and_yours() {
        assert!(diff(&doc(&[A, B]), &doc(&[A, B])).changes.is_empty());
        let d = diff(&doc(&[A, B, C]), &doc(&[A, C]));
        assert_eq!((kinds(&d), d.changes[0].label.as_str(), d.changes[0].after), (vec![Added], "Jobs matter", Some(2)));
        let d = diff(&doc(&[A]), &doc(&[A, B, C]));
        assert_eq!((kinds(&d), d.changes[0].to.len()), (vec![Removed], 2));
        let d = diff(&doc(&[A, B]), &doc(&[A, (B.0, B.1, "jobs fund good schools")]));
        assert_eq!(kinds(&d), [Changed]);
        let d = diff(&doc(&[A, B, C]), &doc(&[C, A, B]));
        assert_eq!((kinds(&d), d.changes[0].label.as_str()), (vec![Moved], "Trade works"));
        let mut mine = doc(&[A]);
        mine.paras[4].runs[0].marks.highlight = Some("yellow".into());
        assert_eq!(kinds(&diff(&doc(&[A]), &mine)), [Format]);
        // Retagged pairs by cite and body; retagged and recut pairs with nothing.
        assert_eq!(kinds(&diff(&doc(&[A]), &doc(&[("New tag", A.1, A.2)]))), [Changed]);
        assert_eq!(kinds(&diff(&doc(&[A]), &doc(&[("New tag", A.1, "recut")]))), [Added, Removed]);
    }

    #[test]
    fn a_permanent_id_pairs_a_renamed_heading() {
        let mut a = doc(&[A]);
        a.paras[1].id = Some("x".into());
        let mut b = a.clone();
        b.paras[1] = Para { id: Some("x".into()), ..Para::text_para(Kind::Block, "Adv 1") };
        assert_eq!(kinds(&diff(&a, &b)), [Changed]);
    }

    #[test]
    fn accepting_everything_makes_the_two_match_but_never_removes_yours() {
        let canon = doc(&[C, A, (B.0, B.1, "jobs fund good schools")]);
        let mut mine = doc(&[A, B, C, ("Mine", "Me 26", "my own card")]);
        for _ in 0..20 {
            let d = diff(&canon, &mine);
            let Some(c) = d.changes.iter().find(|c| c.kind != Removed) else { break };
            mine = Doc::new(accept(&mine, &canon, &d, c, false).expect("applies"));
        }
        let d = diff(&canon, &mine);
        assert_eq!((kinds(&d), d.changes[0].label.as_str()), (vec![Removed], "Mine"));
        let gone = accept(&mine, &canon, &d, &d.changes[0], false).unwrap();
        assert_eq!(Doc::new(gone).plain_text(), canon.plain_text());
    }

    #[test]
    fn keep_both_leaves_yours_as_only_yours() {
        let canon = Doc { paras: { let mut p = doc(&[A]).paras; p[2].id = Some("a".into()); p }, ..Default::default() };
        let mut mine = canon.clone();
        mine.paras[4] = Para::text_para(Kind::Normal, "my cut");
        let d = diff(&canon, &mine);
        let both = Doc::new(accept(&mine, &canon, &d, &d.changes[0], true).unwrap());
        assert_eq!(both.paras.len(), 8);
        assert_eq!(kinds(&diff(&canon, &both)), [Removed]);
    }

    #[test]
    fn the_words_that_differ_are_found_on_each_side() {
        let (a, b) = (doc(&[("T", "C", "one two three four five")]), doc(&[("T", "C", "one 2 3 four 5")]));
        let (x, y) = word_diff(&a, 2..5, &b, 2..5);
        assert_eq!(x, [(Pos::new(4, 4), Pos::new(4, 13)), (Pos::new(4, 19), Pos::new(4, 23))]);
        assert_eq!(y, [(Pos::new(4, 4), Pos::new(4, 7)), (Pos::new(4, 13), Pos::new(4, 14))]);
    }

    #[test]
    fn outline_rows_count_what_their_section_holds() {
        let d = diff(&doc(&[A, B, C]), &doc(&[A, (C.0, C.1, "different")]));
        let mine = nav_marks(&d, d.changes.iter(), false);
        assert_eq!(mine[&0].inside, [1, 1, 0, 0, 0]);
        assert_eq!(mine[&5].own, Some(Changed));
        let canon = nav_marks(&d, d.changes.iter(), true);
        assert_eq!((canon[&5].own, canon[&1].inside), (Some(Added), [1, 1, 0, 0, 0]));
    }
}
