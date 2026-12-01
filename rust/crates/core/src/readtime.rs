//! Read-aloud word counts and read times (`word-count.ts`,
//! `live-read-time.ts`).
//!
//! Two buckets, as in the TS: `other` (headings, tags, analytics and
//! cite-styled text, read at the reader's tag rate) and `body`
//! (highlighted text in body, cite and undertag paragraphs). A word split
//! across two read runs (a highlight changing color mid-word) counts once;
//! an unread piece between breaks the join, so `*U*nited *S*tates` with
//! only U and S highlighted counts two.

use crate::edit::Pos;
use crate::model::*;

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct ReadCounts {
    /// Highlighted body words, read at `wpm`.
    pub body: usize,
    /// Heading, tag, analytic and cite words, read at `tag_wpm`.
    pub other: usize,
}

impl ReadCounts {
    pub fn total(&self) -> usize {
        self.body + self.other
    }
    pub fn add(self, o: ReadCounts) -> ReadCounts {
        ReadCounts { body: self.body + o.body, other: self.other + o.other }
    }
    pub fn sub(self, o: ReadCounts) -> ReadCounts {
        ReadCounts { body: self.body.saturating_sub(o.body), other: self.other.saturating_sub(o.other) }
    }
}

/// A reader (`ReaderConfig`): a flow rate, an optional second rate for
/// tags / analytics / cites, and optional lay rates.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Reader {
    pub name: String,
    pub wpm: f64,
    #[serde(default)]
    pub tag_wpm: Option<f64>,
    #[serde(default)]
    pub lay_wpm: Option<f64>,
    #[serde(default)]
    pub lay_tag_wpm: Option<f64>,
}

impl Reader {
    pub fn new(name: &str, wpm: f64) -> Self {
        Reader { name: name.into(), wpm, tag_wpm: None, lay_wpm: None, lay_tag_wpm: None }
    }
    pub fn has_lay(&self) -> bool {
        self.lay_wpm.is_some_and(|w| w.is_finite() && w > 0.0)
    }
}

/// The TS defaults: Reader 1 at 200 wpm, Reader 2 at 250.
pub fn default_readers() -> Vec<Reader> {
    vec![Reader::new("Reader 1", 200.0), Reader::new("Reader 2", 250.0)]
}

fn usable(r: Option<f64>) -> Option<f64> {
    r.filter(|w| w.is_finite() && *w > 0.0)
}

/// `readTimeSeconds`: None without a usable rate. In lay mode only the lay
/// rates count (never a fallback to the flow rate).
pub fn read_seconds(c: ReadCounts, r: &Reader, lay: bool) -> Option<f64> {
    if lay {
        let l = usable(r.lay_wpm)?;
        let lo = usable(r.lay_tag_wpm).unwrap_or(l);
        return Some((c.body as f64 / l + c.other as f64 / lo) * 60.0);
    }
    let w = usable(Some(r.wpm))?;
    let o = usable(r.tag_wpm).unwrap_or(w);
    Some((c.body as f64 / w + c.other as f64 / o) * 60.0)
}

/// "M:SS" (seconds floored), as `formatSeconds` in `word-count.ts`.
pub fn format_secs(s: f64) -> String {
    let s = s.max(0.0);
    format!("{}:{:02}", (s / 60.0).floor() as u64, (s % 60.0).floor() as u64)
}

/// A reader's time for the counts, or "—" (`formatReadTimeFor`).
pub fn format_time_for(c: ReadCounts, r: &Reader, lay: bool) -> String {
    read_seconds(c, r, lay).map_or("—".into(), format_secs)
}

/// "1,024" (`formatNumber`).
pub fn format_number(n: usize) -> String {
    let s = n.to_string();
    let mut out = String::new();
    for (i, c) in s.chars().enumerate() {
        if i > 0 && (s.len() - i) % 3 == 0 {
            out.push(',');
        }
        out.push(c);
    }
    out
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Bucket {
    Body,
    Other,
}

/// `readAloudBucket` for a run in a paragraph.
fn bucket(p: &Para, m: &Marks) -> Option<Bucket> {
    match p.kind {
        Kind::Tag if m.bold_off => None,
        Kind::Tag | Kind::Analytic | Kind::Pocket | Kind::Hat | Kind::Block => Some(Bucket::Other),
        Kind::Raw => None,
        Kind::Normal | Kind::Undertag => {
            if m.is_highlighted() {
                Some(Bucket::Body)
            } else if m.evidence == Some(Evidence::Cite) {
                Some(Bucket::Other)
            } else {
                None
            }
        }
    }
}

/// Read-aloud counts of paragraph `p` in chars `[a, b)`.
pub fn para_range_counts(p: &Para, a: usize, b: usize) -> ReadCounts {
    let mut c = ReadCounts::default();
    if a >= b {
        return c;
    }
    let (mut prev_counted, mut prev_mid) = (false, false);
    let mut at = 0;
    for r in &p.runs {
        let n = r.text.chars().count();
        let (s, e) = (at.max(a), (at + n).min(b));
        at += n;
        if r.is_atom() {
            // A picture or note ends any word join, like a hard break.
            prev_counted = false;
            continue;
        }
        let Some(bk) = bucket(p, &r.marks) else {
            prev_counted = false;
            continue;
        };
        if s >= e {
            continue;
        }
        let slice: String = r.text.chars().skip(s - (at - n)).take(e - s).collect();
        let words = slice.split_whitespace().count();
        let continues = prev_counted && prev_mid && !slice.starts_with(char::is_whitespace);
        let add = if continues && words > 0 { words - 1 } else { words };
        match bk {
            Bucket::Body => c.body += add,
            Bucket::Other => c.other += add,
        }
        prev_counted = words > 0;
        prev_mid = !slice.ends_with(char::is_whitespace);
    }
    c
}

pub fn para_counts(p: &Para) -> ReadCounts {
    para_range_counts(p, 0, p.len())
}

/// Read-aloud counts of `[from, to)`.
pub fn range_counts(doc: &Doc, from: Pos, to: Pos) -> ReadCounts {
    let (from, to) = (doc.clamp(from.min(to)), doc.clamp(from.max(to)));
    let mut c = ReadCounts::default();
    for k in from.para..=to.para {
        let p = &doc.paras[k];
        let a = if k == from.para { from.offset } else { 0 };
        let b = if k == to.para { to.offset } else { p.len() };
        c = c.add(para_range_counts(p, a, b));
    }
    c
}

/// Cards (Tag headings) touching `[from, to)`, or in the whole document.
pub fn count_cards(doc: &Doc, range: Option<(Pos, Pos)>) -> usize {
    match range {
        None => doc.paras.iter().filter(|p| p.kind == Kind::Tag).count(),
        Some((a, b)) => doc.cards_in(a.para, b.para).into_iter().filter(|&h| doc.paras[h].kind == Kind::Tag).count(),
    }
}

/// Per-paragraph counts with suffix sums, for the whole-document, "Left"
/// and reading-position computations (`suffixTable`). Built once per
/// document change.
#[derive(Clone, Debug, Default)]
pub struct CountTable {
    per: Vec<ReadCounts>,
    /// `suffix[i]` = counts of paragraphs `i..`; `suffix[n]` = zero.
    suffix: Vec<ReadCounts>,
}

impl CountTable {
    pub fn new(doc: &Doc) -> Self {
        Self::from_counts(doc.paras.iter().map(para_counts).collect())
    }

    /// Build from per-paragraph counts (callers may cache those).
    pub fn from_counts(per: Vec<ReadCounts>) -> Self {
        let mut suffix = vec![ReadCounts::default(); per.len() + 1];
        for i in (0..per.len()).rev() {
            suffix[i] = per[i].add(suffix[i + 1]);
        }
        CountTable { per, suffix }
    }

    pub fn whole(&self) -> ReadCounts {
        self.suffix.first().copied().unwrap_or_default()
    }

    /// Counts from `at` to the end (`countRemaining`).
    pub fn remaining(&self, doc: &Doc, at: Pos) -> ReadCounts {
        let at = doc.clamp(at);
        let p = &doc.paras[at.para];
        para_range_counts(p, at.offset, p.len()).add(self.suffix[at.para + 1])
    }

    /// `posAtReadSeconds`: where `secs` of reading from the top are used up.
    pub fn pos_at_seconds(&self, doc: &Doc, secs: f64, r: &Reader, lay: bool) -> Option<Pos> {
        let whole = self.whole();
        let before = |i: usize| read_seconds(whole.sub(self.suffix[i]), r, lay);
        let n = self.per.len();
        let total = before(n)?;
        if secs <= 0.0 {
            return Some(Pos::new(0, 0));
        }
        if secs >= total {
            return Some(doc.end());
        }
        let (mut lo, mut hi) = (0usize, n - 1);
        while lo < hi {
            let mid = (lo + hi) / 2;
            if before(mid + 1).unwrap_or(0.0) >= secs {
                hi = mid;
            } else {
                lo = mid + 1;
            }
        }
        let start = before(lo).unwrap_or(0.0);
        let want = secs - start;
        let p = &doc.paras[lo];
        let (mut a, mut b) = (0usize, p.len());
        while a < b {
            let mid = (a + b) / 2;
            if read_seconds(para_range_counts(p, 0, mid), r, lay).unwrap_or(0.0) >= want {
                b = mid;
            } else {
                a = mid + 1;
            }
        }
        Some(Pos::new(lo, a))
    }
}

/// The smallest container around the cursor (`findEnclosingContainer`):
/// the card, the analytic, or the block section; None on pocket / hat
/// headings and loose content.
pub fn enclosing_container(doc: &Doc, at: Pos) -> Option<(&'static str, Pos, Pos)> {
    let end_of = |r: std::ops::Range<usize>| {
        let last = r.end - 1;
        Pos::new(last, doc.paras[last].len())
    };
    if let Some(h) = crate::cites::card_head(doc, at.para) {
        let label = if doc.paras[h].kind == Kind::Analytic { "Analytic" } else { "Card" };
        return Some((label, Pos::new(h, 0), end_of(doc.card_range(h))));
    }
    let mut i = at.para.min(doc.paras.len() - 1);
    loop {
        match doc.paras[i].kind {
            Kind::Block => return Some(("Block", Pos::new(i, 0), end_of(doc.section_range(i)))),
            Kind::Pocket | Kind::Hat => return None,
            _ if i == 0 => return None,
            _ => i -= 1,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hl(t: &str) -> Run {
        Run::new(t, Marks { highlight: Some("cyan".into()), ..Default::default() })
    }

    #[test]
    fn buckets_and_word_joins() {
        let cite = Marks { evidence: Some(Evidence::Cite), ..Default::default() };
        let d = Doc::new(vec![
            Para::text_para(Kind::Block, "Block title"),
            Para::new(Kind::Tag, vec![Run::plain("Warming bad "), Run::new("and existential", Marks { bold_off: true, ..Default::default() })]),
            Para::new(Kind::Normal, vec![Run::new("Smith 24", cite), Run::plain(" professor "), hl("read this")]),
            Para::new(Kind::Normal, vec![hl("sig"), Run::new("nificant", Marks { highlight: Some("yellow".into()), ..Default::default() }), Run::plain(" not read "), hl("U"), Run::plain("nited "), hl("S"), Run::plain("tates")]),
            Para::new(Kind::Undertag, vec![Run::plain("undertag "), hl("yes")]),
        ]);
        let t = CountTable::new(&d);
        assert_eq!(t.whole(), ReadCounts { body: 2 + 3 + 1, other: 2 + 2 + 2 });
        let r = Reader { tag_wpm: Some(120.0), ..Reader::new("A", 60.0) };
        assert!((read_seconds(t.whole(), &r, false).unwrap() - 9.0).abs() < 1e-9);
        assert_eq!(read_seconds(t.whole(), &r, true), None);
        assert_eq!(format_secs(61.9), "1:01");
        assert_eq!(format_number(1234567), "1,234,567");
    }

    #[test]
    fn remaining_and_position_at_seconds() {
        let d = Doc::new(vec![Para::new(Kind::Normal, vec![hl("one two three four")]), Para::new(Kind::Normal, vec![hl("five six")])]);
        let t = CountTable::new(&d);
        assert_eq!(t.remaining(&d, Pos::new(0, 8)).total(), 4);
        let r = Reader::new("A", 60.0);
        assert_eq!(t.pos_at_seconds(&d, 0.0, &r, false), Some(Pos::new(0, 0)));
        assert_eq!(t.pos_at_seconds(&d, 2.0, &r, false), Some(Pos::new(0, 5)));
        assert_eq!(t.pos_at_seconds(&d, 5.0, &r, false), Some(Pos::new(1, 1)));
        assert_eq!(t.pos_at_seconds(&d, 99.0, &r, false), Some(d.end()));
    }

    #[test]
    fn containers() {
        let d = Doc::new(vec![
            Para::text_para(Kind::Hat, "H"),
            Para::text_para(Kind::Normal, "loose"),
            Para::text_para(Kind::Block, "B"),
            Para::text_para(Kind::Normal, "in block"),
            Para::text_para(Kind::Tag, "T"),
            Para::text_para(Kind::Normal, "body"),
        ]);
        assert_eq!(enclosing_container(&d, Pos::new(1, 0)), None);
        assert_eq!(enclosing_container(&d, Pos::new(3, 0)).unwrap().0, "Block");
        assert_eq!(enclosing_container(&d, Pos::new(5, 0)).map(|c| (c.0, c.1)), Some(("Card", Pos::new(4, 0))));
    }
}
