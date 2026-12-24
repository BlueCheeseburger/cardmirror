//! Document and card cleanup: Convert (Cited) Analytics to Tags
//! (`analyticsToTagsCommand`), Remove Hyperlinks, Link URLs (`autolink.ts`),
//! Extract Undertag (`extractUndertag` in `ribbon-commands.ts`), Fix
//! Formatting Gaps and the automatic gap bridge (`formatting-gaps.ts`,
//! `withGapFix` / `applyFullGapTarget` in `ribbon-commands.ts`), and the
//! match search behind Repair Paragraph Integrity
//! (`repair-paragraph-plugin.ts`).

use regex::Regex;
use std::sync::OnceLock;

use crate::cites::card_head;
use crate::edit::Pos;
use crate::model::*;

/// The scope of the "selection, else the whole document" commands.
fn sel_or_doc(doc: &Doc, from: Pos, to: Pos) -> (Pos, Pos) {
    if from == to {
        (doc.start(), doc.end())
    } else {
        (doc.clamp(from.min(to)), doc.clamp(from.max(to)))
    }
}

// ---------- Analytics → Tags ----------

impl Doc {
    /// Convert Analytics to Tags: every analytic unit in scope (the
    /// selection, or the whole document) becomes a card; with `cited_only`,
    /// only units that have a cite paragraph. The heading keeps its id,
    /// text and marks; numbering is dropped, as in the TS (a new card).
    /// Returns how many were converted.
    pub fn analytics_to_tags(&mut self, from: Pos, to: Pos, cited_only: bool) -> usize {
        let (from, to) = sel_or_doc(self, from, to);
        let heads: Vec<usize> = self.cards_in(from.para, to.para).into_iter().filter(|&h| self.paras[h].kind == Kind::Analytic).collect();
        let mut n = 0;
        for h in heads {
            if cited_only && !self.card_range(h).any(|i| i != h && self.paras[i].kind == Kind::Normal && self.paras[i].has_cite()) {
                continue;
            }
            let p = &mut self.paras[h];
            p.kind = Kind::Tag;
            if p.id.is_none() {
                p.id = Some(new_heading_id());
            }
            p.num_role = NumRole::None;
            p.num_restart = false;
            p.normalize();
            n += 1;
        }
        n
    }

    /// Remove Hyperlinks in the selection, or the whole document.
    pub fn remove_links(&mut self, from: Pos, to: Pos) -> bool {
        let (from, to) = sel_or_doc(self, from, to);
        if !self.slice(from, to).iter().any(|p| p.runs.iter().any(|r| r.marks.link.is_some())) {
            return false;
        }
        self.apply_marks(from, to, |m| m.link = None);
        true
    }

    /// Link URLs in the selection, or the whole document: every unlinked
    /// address touching the scope is linked whole. Returns how many.
    pub fn link_urls(&mut self, from: Pos, to: Pos) -> usize {
        let (from, to) = sel_or_doc(self, from, to);
        let mut jobs = Vec::new();
        for k in from.para..=to.para {
            let p = &self.paras[k];
            if p.kind == Kind::Raw {
                continue;
            }
            let text: String = p.runs.iter().map(|r| if r.is_atom() { " ".to_string() } else { r.text.clone() }).collect();
            for (a, b, href) in find_urls(&text) {
                let (pa, pb) = (Pos::new(k, a), Pos::new(k, b));
                if pb <= from || pa >= to {
                    continue;
                }
                if self.slice(pa, pb).iter().any(|q| q.runs.iter().any(|r| r.marks.link.is_some())) {
                    continue;
                }
                jobs.push((pa, pb, href));
            }
        }
        for (a, b, href) in &jobs {
            self.apply_marks(*a, *b, |m| m.link = Some(href.clone()));
        }
        jobs.len()
    }

    /// Extract Undertag: the selected text, on one line (optionally in
    /// quotes), as a new undertag below the card's tag and any undertags
    /// it already has. Tag cards only. Returns the end of the new undertag.
    pub fn extract_undertag(&mut self, from: Pos, to: Pos, quotes: bool) -> Option<Pos> {
        let (from, to) = (self.clamp(from.min(to)), self.clamp(from.max(to)));
        if from == to {
            return None;
        }
        let h = card_head(self, from.para)?;
        if self.paras[h].kind != Kind::Tag {
            return None;
        }
        let raw: String = self
            .slice(from, to)
            .iter()
            .map(|p| p.runs.iter().map(|r| if r.is_atom() { " ".to_string() } else { r.text.clone() }).collect::<String>())
            .collect::<Vec<_>>()
            .join(" ");
        let raw = raw.trim();
        if raw.is_empty() {
            return None;
        }
        let text = if quotes { format!("\"{raw}\"") } else { raw.to_string() };
        let at = self.card_range(h).filter(|&i| self.paras[i].kind == Kind::Undertag).last().map_or(h + 1, |i| i + 1);
        let mut p = Para::text_para(Kind::Undertag, &text);
        p.zone = self.paras[h].zone;
        let n = p.len();
        self.paras.insert(at, p);
        Some(Pos::new(at, n))
    }
}

// ---------- URLs ----------

/// `findUrls`: (start, end) char offsets and href of every address.
pub fn find_urls(text: &str) -> Vec<(usize, usize, String)> {
    static RE: OnceLock<Regex> = OnceLock::new();
    let re = RE.get_or_init(|| Regex::new("(?i)(?:https?://|www\\.)[^\\s<>\"'\u{201C}\u{201D}\u{2018}\u{2019}]+").unwrap());
    let mut out = Vec::new();
    for m in re.find_iter(text) {
        let raw = trim_tail(m.as_str());
        if raw.chars().count() < 5 || !plausible_host(raw) {
            continue;
        }
        let start = text[..m.start()].chars().count();
        let href = if raw.to_lowercase().starts_with("www.") { format!("https://{raw}") } else { raw.to_string() };
        out.push((start, start + raw.chars().count(), href));
    }
    out
}

fn trim_tail(raw: &str) -> &str {
    let mut s = raw;
    loop {
        let Some(last) = s.chars().last() else { return s };
        if ".,;:!?".contains(last) {
            s = &s[..s.len() - last.len_utf8()];
            continue;
        }
        let opener = match last {
            ')' => '(',
            ']' => '[',
            '}' => '{',
            _ => return s,
        };
        if s.matches(last).count() > s.matches(opener).count() {
            s = &s[..s.len() - 1];
            continue;
        }
        return s;
    }
}

fn plausible_host(s: &str) -> bool {
    let lower = s.to_lowercase();
    let rest = ["https://", "http://", "www."].iter().find(|p| lower.starts_with(*p)).map_or(s, |p| &s[p.len()..]);
    let host = rest.split(['/', '?', '#']).next().unwrap_or("");
    if host.is_empty() {
        return false;
    }
    if lower.starts_with("www.") {
        return host.chars().next().is_some_and(|c| c.is_alphanumeric() || c == '_');
    }
    host.contains('.') || host.contains(':') || host.eq_ignore_ascii_case("localhost")
}

/// `addressBefore`: the address that ends at the cursor (only the trailing
/// punctuation the trimmer drops may follow it), as (start, end, href)
/// char offsets into `before`.
pub fn address_before(before: &str) -> Option<(usize, usize, String)> {
    let chars: Vec<char> = before.chars().collect();
    let word_start = chars.iter().rposition(|&c| c == ' ' || c == '\u{a0}').map_or(0, |i| i + 1);
    let word: String = chars[word_start..].iter().collect();
    let (s, e, href) = find_urls(&word).pop()?;
    let tail: String = word.chars().skip(e).collect();
    if !tail.chars().all(|c| ".,;:!?)]}".contains(c)) {
        return None;
    }
    Some((word_start + s, word_start + e, href))
}

/// `detectLinkHref`: selected text that already is an address, as a link
/// target — a scheme, a `www.` domain, or a bare domain on a common TLD.
pub fn detect_link_href(text: &str) -> Option<String> {
    const TLDS: &[&str] = &[
        "com", "org", "net", "edu", "gov", "mil", "io", "co", "us", "uk", "info", "biz", "me", "tv", "app", "dev", "ai", "ca", "au", "de", "fr", "jp", "cn", "ru", "br",
        "in", "nl", "se", "ch", "es", "it", "xyz", "online", "site", "blog", "news", "edu.au", "co.uk", "org.uk",
    ];
    static SCHEME: OnceLock<Regex> = OnceLock::new();
    static WWW: OnceLock<Regex> = OnceLock::new();
    static DOMAIN: OnceLock<Regex> = OnceLock::new();
    let t = text.trim();
    if t.is_empty() || t.chars().any(char::is_whitespace) {
        return None;
    }
    if SCHEME.get_or_init(|| Regex::new(r"(?i)^[a-z][a-z0-9+.-]*://").unwrap()).is_match(t) {
        return Some(t.to_string());
    }
    if WWW.get_or_init(|| Regex::new(r"(?i)^www\.[^./]+\.").unwrap()).is_match(t) {
        return Some(format!("https://{t}"));
    }
    let caps = DOMAIN.get_or_init(|| Regex::new(r"(?i)^[a-z0-9-]+(?:\.[a-z0-9-]+)*\.([a-z.]{2,24})(/\S*)?$").unwrap()).captures(t)?;
    TLDS.contains(&caps[1].to_lowercase().as_str()).then(|| format!("https://{t}"))
}

// ---------- Formatting gaps ----------

/// `formattingGapClass`.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GapClass {
    /// `. , ; : ? ( ) !` and space.
    Both,
    Whitespace,
}

impl GapClass {
    fn is_gap(self, c: char) -> bool {
        match self {
            GapClass::Both => ".,;:?()! ".contains(c),
            GapClass::Whitespace => c == ' ',
        }
    }
}

/// `GAP_WORD_CLASS` / `WORD_CHAR_RE`.
fn is_bookend(c: char) -> bool {
    c.is_ascii_alphanumeric() || "'\"\u{2018}\u{2019}\u{201C}\u{201D}".contains(c)
}

/// `classifyChar(...) === 'punct'`.
fn is_punct(c: char) -> bool {
    !(c == '\'' || c == '\u{2019}' || c.is_alphanumeric() || c.is_whitespace())
}

/// A gap found between two bookend characters of one paragraph.
struct Gap {
    para: usize,
    /// Chars strictly between the bookends.
    from: usize,
    to: usize,
    first: Marks,
    last: Marks,
}

/// Text chars of paragraph `k` within `[a, b)`: (offset, char, marks).
/// Pictures and notes are skipped, as the TS walks text nodes only.
fn chars_in(p: &Para, a: usize, b: usize) -> Vec<(usize, char, &Marks)> {
    let mut out = Vec::new();
    let mut at = 0;
    for r in &p.runs {
        for c in r.text.chars() {
            if !r.is_atom() && at >= a && at < b {
                out.push((at, c, &r.marks));
            }
            at += 1;
        }
    }
    out
}

/// `forEachGap`: word-to-word gaps in the body paragraphs of `[from, to)`.
/// `any_edge`: any character that is neither a space nor a gap character is a
/// word edge ("50%", "word \u{2014}"), for a filtered paint.
fn gaps(doc: &Doc, from: Pos, to: Pos, class: GapClass, any_edge: bool) -> Vec<Gap> {
    let is_bookend = |c: char| if any_edge { !c.is_whitespace() && !class.is_gap(c) } else { is_bookend(c) };
    let mut out = Vec::new();
    for k in from.para..=to.para.min(doc.paras.len() - 1) {
        let p = &doc.paras[k];
        // Structural paragraphs never bridge.
        if p.kind != Kind::Normal {
            continue;
        }
        let a = if k == from.para { from.offset } else { 0 };
        let b = if k == to.para { to.offset } else { p.len() };
        if a >= b {
            continue;
        }
        let cs = chars_in(p, a, b);
        let mut i = 0;
        while i < cs.len() {
            if is_bookend(cs[i].1) {
                let mut j = i + 1;
                while j < cs.len() && class.is_gap(cs[j].1) {
                    j += 1;
                }
                if j > i + 1 && j < cs.len() && is_bookend(cs[j].1) {
                    out.push(Gap { para: k, from: cs[i + 1].0, to: cs[j - 1].0 + 1, first: cs[i].2.clone(), last: cs[j].2.clone() });
                    i = j;
                    continue;
                }
            }
            i += 1;
        }
    }
    out
}

fn has_u(m: &Marks) -> bool {
    m.evidence == Some(Evidence::Underline) || m.underline_direct
}

/// The smaller-effective-size bookend's explicit size (font_size rule).
fn target_size(g: &Gap, pt: &dyn Fn(&Marks) -> f32) -> Option<u32> {
    let (fe, le) = (pt(&g.first), pt(&g.last));
    if fe < le {
        g.first.size
    } else if le < fe {
        g.last.size
    } else if g.first.size.is_some() && g.last.size.is_some() {
        g.first.size
    } else {
        None
    }
}

impl Doc {
    /// Fix Formatting Gaps (selection, or the whole document): each short
    /// word-to-word gap takes the marks both bookends share and loses the
    /// ones they don't. `pt` is a run's effective size in a body paragraph.
    pub fn fix_formatting_gaps(&mut self, from: Pos, to: Pos, class: GapClass, pt: &dyn Fn(&Marks) -> f32) -> bool {
        let (from, to) = sel_or_doc(self, from, to);
        let before = self.paras.clone();
        for g in gaps(self, from, to, class, false) {
            let (fm, lm) = (&g.first, &g.last);
            let named = if has_u(fm) && has_u(lm) {
                Some(Evidence::Underline)
            } else if fm.evidence == Some(Evidence::Emphasis) && lm.evidence == Some(Evidence::Emphasis) {
                Some(Evidence::Emphasis)
            } else if fm.evidence == Some(Evidence::Cite) && lm.evidence == Some(Evidence::Cite) {
                Some(Evidence::Cite)
            } else if (has_u(fm) && lm.evidence == Some(Evidence::Emphasis)) || (fm.evidence == Some(Evidence::Emphasis) && has_u(lm)) {
                Some(Evidence::Underline)
            } else {
                None
            };
            let hl = if fm.highlight.is_some() && lm.highlight.is_some() { fm.highlight.clone() } else { None };
            let sh = if fm.shading.is_some() && lm.shading.is_some() { fm.shading.clone() } else { None };
            let size = target_size(&g, pt);
            self.apply_marks(Pos::new(g.para, g.from), Pos::new(g.para, g.to), |m| {
                m.evidence = named;
                m.underline_direct = false;
                m.highlight = hl.clone();
                m.shading = sh.clone();
                m.size = size;
            });
        }
        self.paras != before
    }

    /// The automatic bridge after a formatting command (`withGapFix`):
    /// only the gaps at the edges of each operating range are normalized.
    /// `named` is true for the underline / emphasis / cite commands, which
    /// alone may rewrite that family; `pt` enables the size rule (the size
    /// commands only).
    pub fn bridge_gaps(&mut self, ranges: &[(Pos, Pos)], named: bool, class: GapClass, pt: Option<&dyn Fn(&Marks) -> f32>) {
        self.bridge_edges(ranges, named, class, pt, false);
    }

    /// The same around the pieces a filtered paint touched, each its own
    /// range, so the space between two painted words fills.
    pub fn bridge_painted(&mut self, pieces: &[(Pos, Pos)], class: GapClass) {
        self.bridge_edges(pieces, false, class, None, true);
    }

    fn bridge_edges(&mut self, ranges: &[(Pos, Pos)], named: bool, class: GapClass, pt: Option<&dyn Fn(&Marks) -> f32>, any_edge: bool) {
        for &(rf, rt) in ranges {
            let (rf, rt) = (self.clamp(rf.min(rt)), self.clamp(rf.max(rt)));
            // Only gap content selected: a deliberate choice, honored.
            if !self.text_in(rf, rt).chars().any(is_bookend) {
                continue;
            }
            let (sf, st) = self.expand_to_bookends(rf, rt, class);
            for g in gaps(self, sf, st, class, any_edge) {
                let gp = |o: usize| Pos::new(g.para, o);
                let internal = g.from >= 1 && gp(g.from - 1) >= rf && gp(g.to) < rt;
                if internal {
                    continue;
                }
                let chars: Vec<char> = self.paras[g.para].text().chars().collect();
                let in_sel = |o: usize| gp(o) >= rf && gp(o) < rt;
                let punct = |o: usize| chars.get(o).is_some_and(|&c| is_punct(c));
                // `gapModRange`: explicitly selected punctuation stays.
                let mut mf = g.from;
                while mf < g.to && in_sel(mf) && punct(mf) {
                    mf += 1;
                }
                if mf > g.from && mf < g.to && gp(g.to) <= rt {
                    mf = g.to;
                }
                let mut mt = g.to;
                while mt > mf && in_sel(mt - 1) && punct(mt - 1) {
                    mt -= 1;
                }
                if mf >= mt {
                    continue;
                }
                // `gapStripRange`: punctuation attached to the bookend outside
                // the range belongs to that word.
                let (mut sf2, mut st2) = (mf, mt);
                if g.from == 0 || gp(g.from - 1) < rf {
                    let mut q = g.from;
                    while q < g.to && punct(q) {
                        q += 1;
                    }
                    sf2 = sf2.max(q);
                }
                if gp(g.to) >= rt {
                    let mut q = g.to;
                    while q > g.from && punct(q - 1) {
                        q -= 1;
                    }
                    st2 = st2.min(q);
                }
                let (sf2, st2) = if sf2 < st2 { (sf2, st2) } else { (mf, mf) };
                self.apply_gap_target(&g, mf, mt, sf2, st2, named, pt);
            }
        }
    }

    /// `expandToAdjacentBookends`.
    fn expand_to_bookends(&self, from: Pos, to: Pos, class: GapClass) -> (Pos, Pos) {
        let fc: Vec<char> = self.paras[from.para].text().chars().collect();
        let mut f = from.offset;
        while f > 0 && class.is_gap(fc[f - 1]) {
            f -= 1;
        }
        if f > 0 {
            f -= 1;
        }
        let tc: Vec<char> = self.paras[to.para].text().chars().collect();
        let mut t = to.offset;
        while t < tc.len() && class.is_gap(tc[t]) {
            t += 1;
        }
        if t < tc.len() {
            t += 1;
        }
        (Pos::new(from.para, f), Pos::new(to.para, t))
    }

    /// `applyFullGapTarget`.
    #[allow(clippy::too_many_arguments)]
    fn apply_gap_target(&mut self, g: &Gap, mf: usize, mt: usize, sf: usize, st: usize, named: bool, pt: Option<&dyn Fn(&Marks) -> f32>) {
        let (fm, lm) = (&g.first, &g.last);
        let k = g.para;
        let (m_from, m_to) = (Pos::new(k, mf), Pos::new(k, mt));
        let strip = sf < st;
        let (s_from, s_to) = (Pos::new(k, sf), Pos::new(k, st));
        if named {
            let fe = fm.evidence == Some(Evidence::Emphasis);
            let le = lm.evidence == Some(Evidence::Emphasis);
            let target = if fe && le && self.all_chars(m_from, m_to, |m| m.evidence == Some(Evidence::Emphasis)) {
                Some(Some(Evidence::Emphasis))
            } else if (has_u(fm) || fe) && (has_u(lm) || le) {
                Some(Some(Evidence::Underline))
            } else if fm.evidence == Some(Evidence::Cite) && lm.evidence == Some(Evidence::Cite) {
                Some(Some(Evidence::Cite))
            } else {
                None
            };
            match target {
                Some(e) => self.apply_marks(m_from, m_to, |m| {
                    m.evidence = e;
                    m.underline_direct = false;
                }),
                None if strip => self.apply_marks(s_from, s_to, |m| {
                    m.evidence = None;
                    m.underline_direct = false;
                }),
                None => {}
            }
        }
        match (&fm.highlight, &lm.highlight) {
            (Some(c), Some(_)) => {
                let c = c.clone();
                self.apply_marks(m_from, m_to, |m| m.highlight = Some(c.clone()));
            }
            _ if strip => self.apply_marks(s_from, s_to, |m| m.highlight = None),
            _ => {}
        }
        match (&fm.shading, &lm.shading) {
            (Some(c), Some(_)) => {
                let c = c.clone();
                self.apply_marks(m_from, m_to, |m| m.shading = Some(c.clone()));
            }
            _ if strip => self.apply_marks(s_from, s_to, |m| m.shading = None),
            _ => {}
        }
        if let Some(pt) = pt {
            match target_size(g, pt) {
                Some(hp) => self.apply_marks(m_from, m_to, |m| m.size = Some(hp)),
                None if strip => self.apply_marks(s_from, s_to, |m| m.size = None),
                None => {}
            }
        }
    }

    /// Every text char in `[from, to)` satisfies `pred` (`rangeFullyHasMark`).
    fn all_chars(&self, from: Pos, to: Pos, pred: impl Fn(&Marks) -> bool) -> bool {
        if to <= from {
            return false;
        }
        self.slice(from, to).iter().all(|p| p.runs.iter().filter(|r| !r.is_atom()).all(|r| pred(&r.marks)))
    }
}

// ---------- Repair Paragraph Integrity ----------

/// `normalizeForMatch` on a lowercased string: (folded chars, map from
/// folded index to original char index, with a final entry for the end).
fn fold_for_match(s: &str) -> (Vec<char>, Vec<usize>) {
    static DASH: OnceLock<Regex> = OnceLock::new();
    let dash = DASH.get_or_init(|| Regex::new(r"^\p{Dash}$").unwrap());
    let src: Vec<char> = s
        .chars()
        .map(|c| {
            let c = c.to_lowercase().next().unwrap_or(c);
            match c {
                '\u{2018}' | '\u{2019}' | '\u{201A}' | '\u{201B}' => '\'',
                '\u{201C}' | '\u{201D}' | '\u{201E}' | '\u{201F}' => '"',
                c if dash.is_match(c.encode_utf8(&mut [0; 4])) => '-',
                c => c,
            }
        })
        .collect();
    let (mut out, mut map) = (Vec::new(), Vec::new());
    let mut i = 0;
    while i < src.len() {
        map.push(i);
        if src[i] == '.' && src.get(i + 1) == Some(&'.') && src.get(i + 2) == Some(&'.') {
            out.push('…');
            i += 3;
        } else {
            out.push(src[i]);
            i += 1;
        }
    }
    map.push(src.len());
    (out, map)
}

/// `findBodyMatches`: every occurrence of `query` in the body paragraphs
/// (body, cite and undertag; never the heading) of the card headed at
/// `head`, as (para, from, to).
pub fn repair_matches(doc: &Doc, head: usize, query: &str) -> Vec<(usize, usize, usize)> {
    let (needle, _) = fold_for_match(query.trim());
    if needle.is_empty() {
        return Vec::new();
    }
    let mut out = Vec::new();
    for k in doc.card_range(head) {
        let p = &doc.paras[k];
        if k == head || !matches!(p.kind, Kind::Normal | Kind::Undertag) {
            continue;
        }
        let (hay, map) = fold_for_match(&p.text());
        let mut i = 0;
        while i + needle.len() <= hay.len() {
            if hay[i..i + needle.len()] == needle[..] {
                out.push((k, map[i], map[i + needle.len()]));
                i += needle.len();
            } else {
                i += 1;
            }
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;

    fn r(t: &str, m: Marks) -> Run {
        Run::new(t, m)
    }
    fn ul() -> Marks {
        Marks { evidence: Some(Evidence::Underline), ..Default::default() }
    }
    fn em() -> Marks {
        Marks { evidence: Some(Evidence::Emphasis), ..Default::default() }
    }

    #[test]
    fn analytics_become_tags() {
        let cite = Marks { evidence: Some(Evidence::Cite), ..Default::default() };
        let mut d = Doc::new(vec![
            Para::text_para(Kind::Analytic, "bare"),
            Para::text_para(Kind::Normal, "x"),
            Para::text_para(Kind::Analytic, "cited"),
            Para::new(Kind::Normal, vec![r("Smith 24", cite)]),
        ]);
        let id = d.paras[2].id.clone();
        assert_eq!(d.analytics_to_tags(Pos::new(0, 0), Pos::new(0, 0), true), 1);
        assert_eq!((d.paras[0].kind, d.paras[2].kind), (Kind::Analytic, Kind::Tag));
        assert_eq!(d.paras[2].id, id);
        assert_eq!(d.analytics_to_tags(Pos::new(0, 0), Pos::new(0, 0), false), 1);
    }

    #[test]
    fn urls_found_and_linked() {
        let u = find_urls("see (https://x.org/a), www.foo.com. and https://en.wikipedia.org/wiki/Foo_(bar) or http://nohost");
        let hrefs: Vec<_> = u.iter().map(|x| x.2.as_str()).collect();
        assert_eq!(hrefs, vec!["https://x.org/a", "https://www.foo.com", "https://en.wikipedia.org/wiki/Foo_(bar)"]);
        assert_eq!(u[0].0, 5);
        let mut d = Doc::new(vec![Para::text_para(Kind::Normal, "go to www.a.com now and https://b.org.")]);
        assert_eq!(d.link_urls(Pos::new(0, 0), Pos::new(0, 0)), 2);
        assert_eq!(d.link_urls(Pos::new(0, 0), Pos::new(0, 0)), 0, "never re-linked");
        assert!(d.paras[0].runs.iter().any(|r| r.text == "https://b.org" && r.marks.link.as_deref() == Some("https://b.org")));
        assert!(d.remove_links(Pos::new(0, 7), Pos::new(0, 9)));
        assert!(d.remove_links(Pos::new(0, 0), Pos::new(0, 0)));
        assert!(!d.remove_links(Pos::new(0, 0), Pos::new(0, 0)));
        assert_eq!(address_before("visit https://x.org/a)."), Some((6, 21, "https://x.org/a".into())));
        assert_eq!(address_before("visit https://x.org/a\""), None);
        assert_eq!(detect_link_href("healthcare.digital"), None);
        assert_eq!(detect_link_href("nytimes.com/x").as_deref(), Some("https://nytimes.com/x"));
        assert_eq!(detect_link_href("www.a.org").as_deref(), Some("https://www.a.org"));
        assert_eq!(detect_link_href("ftp://h/x").as_deref(), Some("ftp://h/x"));
        assert_eq!(detect_link_href("e.g."), None);
    }

    #[test]
    fn extract_undertag_goes_below_existing() {
        let mut d = Doc::new(vec![Para::text_para(Kind::Tag, "T"), Para::text_para(Kind::Undertag, "u1"), Para::text_para(Kind::Normal, "the key phrase here")]);
        let p = d.extract_undertag(Pos::new(2, 4), Pos::new(2, 14), true).unwrap();
        assert_eq!(d.paras[2].kind, Kind::Undertag);
        assert_eq!(d.paras[2].text(), "\"key phrase\"");
        assert_eq!(p, Pos::new(2, 12));
        assert_eq!(d.paras[3].text(), "the key phrase here");
    }

    #[test]
    fn fix_gaps_bridges_and_strips() {
        let hl = Marks { highlight: Some("cyan".into()), ..ul() };
        let mut d = Doc::new(vec![Para::new(Kind::Normal, vec![r("one", hl.clone()), Run::plain(", "), r("two", hl.clone()), r(" ", Marks { highlight: Some("cyan".into()), ..Default::default() }), Run::plain("three")])]);
        assert!(d.fix_formatting_gaps(Pos::new(0, 0), Pos::new(0, 0), GapClass::Both, &|_| 11.0));
        let runs: Vec<_> = d.paras[0].runs.iter().map(|r| (r.text.clone(), r.marks.highlight.is_some(), r.marks.evidence)).collect();
        assert_eq!(runs, vec![("one, two".into(), true, Some(Evidence::Underline)), (" three".into(), false, None)]);
        // Whitespace-only class leaves ", " alone.
        let mut d = Doc::new(vec![Para::new(Kind::Normal, vec![r("one", ul()), Run::plain(", "), r("two", ul())])]);
        assert!(!d.fix_formatting_gaps(Pos::new(0, 0), Pos::new(0, 0), GapClass::Whitespace, &|_| 11.0));
        // Structural paragraphs never bridge.
        let mut d = Doc::new(vec![Para::new(Kind::Tag, vec![r("a", Marks { highlight: Some("cyan".into()), ..Default::default() }), Run::plain(" "), r("b", Marks { highlight: Some("cyan".into()), ..Default::default() })])]);
        assert!(!d.fix_formatting_gaps(Pos::new(0, 0), Pos::new(0, 0), GapClass::Both, &|_| 11.0));
    }

    #[test]
    fn auto_bridge_edges_only() {
        // "aa bb cc": underline "cc" after "aa" is underlined → the gap
        // before "bb"? No: bb is plain, so nothing bridges; underlining bb
        // then fills both edge gaps.
        let mut d = Doc::new(vec![Para::new(Kind::Normal, vec![r("aa", ul()), Run::plain(" bb "), r("cc", ul())])]);
        d.apply_marks(Pos::new(0, 3), Pos::new(0, 5), |m| m.evidence = Some(Evidence::Underline));
        d.bridge_gaps(&[(Pos::new(0, 3), Pos::new(0, 5))], true, GapClass::Both, None);
        assert_eq!(d.paras[0].runs.len(), 1, "{:?}", d.paras[0].runs);
        // Two emphasized words joined by underline.
        let mut d = Doc::new(vec![Para::new(Kind::Normal, vec![r("aa", em()), Run::plain(" bb")])]);
        d.apply_marks(Pos::new(0, 3), Pos::new(0, 5), |m| m.evidence = Some(Evidence::Emphasis));
        d.bridge_gaps(&[(Pos::new(0, 3), Pos::new(0, 5))], true, GapClass::Both, None);
        assert_eq!(d.paras[0].runs[1].text, " ");
        assert_eq!(d.paras[0].runs[1].marks.evidence, Some(Evidence::Underline));
        // A highlight command leaves underline alone but bridges highlight.
        let h = |t: &str| r(t, Marks { highlight: Some("cyan".into()), ..Default::default() });
        let mut d = Doc::new(vec![Para::new(Kind::Normal, vec![h("aa"), Run::plain(" bb")])]);
        d.apply_marks(Pos::new(0, 3), Pos::new(0, 5), |m| m.highlight = Some("cyan".into()));
        d.bridge_gaps(&[(Pos::new(0, 3), Pos::new(0, 5))], false, GapClass::Both, None);
        assert_eq!(d.paras[0].runs.len(), 1);
        // A period highlighted on its own survives highlighting the next word.
        let mut d = Doc::new(vec![Para::new(Kind::Normal, vec![Run::plain("aa"), h("."), Run::plain(" bb")])]);
        d.apply_marks(Pos::new(0, 4), Pos::new(0, 6), |m| m.highlight = Some("cyan".into()));
        d.bridge_gaps(&[(Pos::new(0, 4), Pos::new(0, 6))], false, GapClass::Both, None);
        assert_eq!(d.paras[0].runs.iter().map(|r| (r.text.as_str(), r.marks.highlight.is_some())).collect::<Vec<_>>(), vec![("aa", false), (".", true), (" ", false), ("bb", true)]);
    }

    #[test]
    fn repair_matches_fold_and_skip_heading() {
        let d = Doc::new(vec![Para::text_para(Kind::Tag, "The tag"), Para::text_para(Kind::Normal, "the body’s start... the end"), Para::text_para(Kind::Tag, "Next")]);
        assert_eq!(repair_matches(&d, 0, "THE").len(), 2);
        assert_eq!(repair_matches(&d, 0, "body's"), vec![(1, 4, 10)]);
        assert_eq!(repair_matches(&d, 0, "start… the"), vec![(1, 11, 23)]);
        assert!(repair_matches(&d, 0, "  ").is_empty());
    }
}
