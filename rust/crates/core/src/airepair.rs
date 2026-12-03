//! AI Repair Text and Repair Formatting (`ai/repair-text.ts`,
//! `ai/repair-formatting.ts`, `exotic-whitespace.ts`): the prompts, reading
//! the model's reply, finding each fix in the document, and applying it.
//!
//! Both work on a *region*: the paragraphs a selection covers, cut out as a
//! small document so positions are relative to it. The app translates them
//! back through the lease when it applies them to the real document.

use crate::edit::Pos;
use crate::model::*;
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

pub const DEFAULT_REPAIR_PROMPT: &str = include_str!("ai_repair_text_prompt.txt");
pub const DEFAULT_FORMAT_REPAIR_PROMPT: &str = include_str!("ai_repair_fmt_prompt.txt");

// ------------------------------------------------------------ exotic space

pub fn foldable_space(c: char) -> bool {
    matches!(c as u32, 0x00a0 | 0x1680 | 0x2000..=0x200a | 0x202f | 0x205f | 0x3000)
}
pub fn unicode_break(c: char) -> bool {
    matches!(c as u32, 0x000b | 0x000c | 0x0085 | 0x2028 | 0x2029)
}
pub fn strippable_invisible(c: char) -> bool {
    matches!(c as u32, 0x00ad | 0x200b | 0x200c | 0x200d | 0xfeff)
}

#[derive(Clone, Debug, PartialEq)]
pub struct Located {
    pub from: Pos,
    pub to: Pos,
    pub replace: String,
}

/// `collectExoticWhitespaceFixes`: foldable spaces and break characters
/// become a space, soft hyphens and zero-widths are dropped; adjacent edits
/// merge. Ascending, non-overlapping.
pub fn exotic_whitespace_fixes(paras: &[Para]) -> Vec<Located> {
    let mut fixes: Vec<Located> = Vec::new();
    for (pi, p) in paras.iter().enumerate() {
        if p.kind == Kind::Raw {
            continue;
        }
        let mut off = 0;
        for r in &p.runs {
            for c in r.text.chars() {
                if !r.is_atom() {
                    let rep = if foldable_space(c) || unicode_break(c) { Some(" ") } else if strippable_invisible(c) { Some("") } else { None };
                    if let Some(rep) = rep {
                        match fixes.last_mut() {
                            Some(prev) if prev.to == Pos::new(pi, off) => {
                                prev.to = Pos::new(pi, off + 1);
                                prev.replace.push_str(rep);
                            }
                            _ => fixes.push(Located { from: Pos::new(pi, off), to: Pos::new(pi, off + 1), replace: rep.into() }),
                        }
                    }
                }
                off += 1;
            }
        }
    }
    fixes
}

// ------------------------------------------------------------- JSON slips

/// The model's most common JSON slip: an unescaped double quote or literal
/// newline inside a string.
pub fn salvage_json(s: &str) -> String {
    let c: Vec<char> = s.chars().collect();
    let mut out = String::new();
    let mut in_str = false;
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if !in_str {
            if ch == '"' {
                in_str = true;
            }
            out.push(ch);
            i += 1;
            continue;
        }
        if ch == '\\' {
            out.push(ch);
            if let Some(n) = c.get(i + 1) {
                out.push(*n);
            }
            i += 2;
            continue;
        }
        if ch == '"' {
            let mut j = i + 1;
            while j < c.len() && c[j].is_whitespace() {
                j += 1;
            }
            match c.get(j) {
                None | Some(',' | '}' | ']' | ':') => {
                    in_str = false;
                    out.push(ch);
                }
                _ => out.push_str("\\\""),
            }
            i += 1;
            continue;
        }
        if ch == '\n' {
            out.push_str("\\n");
        } else if ch != '\r' {
            out.push(ch);
        }
        i += 1;
    }
    out
}

/// Balanced top-level `{...}` chunks, string-aware.
pub fn extract_json_objects(s: &str) -> Vec<String> {
    let c: Vec<char> = s.chars().collect();
    let (mut out, mut depth, mut start, mut in_str) = (Vec::new(), 0i32, None::<usize>, false);
    let mut i = 0;
    while i < c.len() {
        let ch = c[i];
        if in_str {
            if ch == '\\' {
                i += 1;
            } else if ch == '"' {
                in_str = false;
            }
        } else if ch == '"' {
            if depth > 0 {
                in_str = true;
            }
        } else if ch == '{' {
            if depth == 0 {
                start = Some(i);
            }
            depth += 1;
        } else if ch == '}' && depth > 0 {
            depth -= 1;
            if depth == 0 {
                if let Some(s0) = start.take() {
                    out.push(c[s0..=i].iter().collect());
                }
            }
        }
        i += 1;
    }
    out
}

#[derive(Clone, Debug, PartialEq)]
pub struct RepairFix {
    pub find: String,
    pub replace: String,
}

/// `parseRepairResponse`: tolerant of fences, unescaped quotes, several
/// top-level objects. Errors only when nothing parses.
pub fn parse_repair_response(text: &str) -> Result<Vec<RepairFix>, String> {
    let (Some(a), Some(b)) = (text.find('{'), text.rfind('}')) else { return Err("Repair response had no JSON object.".into()) };
    if b <= a {
        return Err("Repair response had no JSON object.".into());
    }
    let raw = &text[a..=b];
    let fixes: Vec<Value> = match serde_json::from_str::<Value>(raw) {
        Ok(v) => v["fixes"].as_array().cloned().unwrap_or_default(),
        Err(e) => match serde_json::from_str::<Value>(&salvage_json(raw)) {
            Ok(v) => v["fixes"].as_array().cloned().unwrap_or_default(),
            Err(_) => {
                let mut merged = Vec::new();
                let mut parsed = 0;
                for ch in extract_json_objects(&salvage_json(raw)) {
                    if let Ok(o) = serde_json::from_str::<Value>(&ch) {
                        parsed += 1;
                        if let Some(f) = o["fixes"].as_array() {
                            merged.extend(f.iter().cloned());
                        }
                    }
                }
                if parsed == 0 {
                    return Err(format!("Repair response was not valid JSON: {e}"));
                }
                merged
            }
        },
    };
    Ok(fixes
        .iter()
        .filter_map(|f| {
            let (find, rep) = (f["find"].as_str()?, f["replace"].as_str()?);
            (!find.is_empty() && find != rep).then(|| RepairFix { find: find.into(), replace: rep.into() })
        })
        .collect())
}

// ------------------------------------------------------------- flattening

pub struct Flat {
    pub text: Vec<char>,
    /// The position immediately before flat char `i`.
    pub pos: Vec<Pos>,
}

/// The paragraphs as text with `\n` between blocks and a char -> position map
/// (pictures and notes skipped).
pub fn flatten(paras: &[Para]) -> Flat {
    let (mut text, mut pos) = (Vec::new(), Vec::new());
    let mut last_block: Option<usize> = None;
    let mut prev_end = Pos::new(0, 0);
    for (pi, p) in paras.iter().enumerate() {
        if p.kind == Kind::Raw {
            continue;
        }
        let mut off = 0;
        let mut any = false;
        for r in &p.runs {
            for c in r.text.chars() {
                if !r.is_atom() {
                    if !any {
                        if last_block.is_some() && !text.is_empty() {
                            text.push('\n');
                            pos.push(prev_end);
                        }
                        any = true;
                    }
                    text.push(c);
                    pos.push(Pos::new(pi, off));
                    prev_end = Pos::new(pi, off + 1);
                }
                off += 1;
            }
        }
        if any {
            last_block = Some(pi);
        }
    }
    Flat { text, pos }
}

fn end_pos(flat: &Flat, idx: usize) -> Pos {
    if idx < flat.pos.len() {
        return flat.pos[idx];
    }
    let l = flat.pos.last().copied().unwrap_or_default();
    Pos::new(l.para, l.offset + 1)
}

// ---------------------------------------------------------------- folding

struct Folded {
    norm: Vec<char>,
    map: Vec<usize>,
}

fn fold_with_map(s: &[char], lower: bool) -> Folded {
    let (mut norm, mut map) = (Vec::new(), Vec::new());
    for (i, &ch) in s.iter().enumerate() {
        let out: Vec<char> = match ch {
            '\u{2018}' | '\u{2019}' | '\u{201A}' => vec!['\''],
            '\u{201C}' | '\u{201D}' | '\u{201E}' => vec!['"'],
            '\u{2014}' | '\u{2013}' | '\u{2012}' => vec!['-'],
            '\t' | '\n' => vec![' '],
            c if foldable_space(c) || unicode_break(c) => vec![' '],
            '\u{FB00}' => vec!['f', 'f'],
            '\u{FB01}' => vec!['f', 'i'],
            '\u{FB02}' => vec!['f', 'l'],
            '\u{FB03}' => vec!['f', 'f', 'i'],
            '\u{FB04}' => vec!['f', 'f', 'l'],
            c if strippable_invisible(c) => vec![],
            c => vec![c],
        };
        for o in out {
            let o = if lower {
                let mut l = o.to_lowercase();
                match (l.next(), l.next()) {
                    (Some(x), None) => x,
                    _ => o,
                }
            } else {
                o
            };
            norm.push(o);
            map.push(i);
        }
    }
    Folded { norm, map }
}

fn find_sub(hay: &[char], needle: &[char], from: usize) -> Option<usize> {
    if needle.is_empty() || hay.len() < needle.len() || from > hay.len() - needle.len() {
        return None;
    }
    (from..=hay.len() - needle.len()).find(|&i| hay[i..i + needle.len()] == *needle)
}

struct Hit {
    from: Pos,
    to: Pos,
    replace: String,
    cursor_flat: usize,
}

fn locate_normalized(flat: &Flat, hay: &Folded, fix: &RepairFix, cursor: usize) -> Option<Hit> {
    let fc: Vec<char> = fix.find.chars().collect();
    let rc: Vec<char> = fix.replace.chars().collect();
    let nf = fold_with_map(&fc, true);
    let nr = fold_with_map(&rc, true);
    if nf.norm.is_empty() {
        return None;
    }
    let mut idx: Option<usize> = None;
    let mut i = find_sub(&hay.norm, &nf.norm, 0);
    while let Some(k) = i {
        if hay.map[k] >= cursor {
            idx = Some(k);
            break;
        }
        if idx.is_none() {
            idx = Some(k);
        }
        i = find_sub(&hay.norm, &nf.norm, k + 1);
    }
    let idx = idx?;
    let flat_end = hay.map[idx + nf.norm.len() - 1] + 1;

    let nfc = fold_with_map(&fc, false);
    let nrc = fold_with_map(&rc, false);
    let cased = nfc.norm.len() == nf.norm.len() && nrc.norm.len() == nr.norm.len();
    let (f_norm, r_norm) = if cased { (&nfc.norm, &nrc.norm) } else { (&nf.norm, &nr.norm) };
    let mut p = 0;
    while p < f_norm.len() && p < r_norm.len() && f_norm[p] == r_norm[p] {
        p += 1;
    }
    let mut s = 0;
    while s < f_norm.len() - p && s < r_norm.len() - p && f_norm[f_norm.len() - 1 - s] == r_norm[r_norm.len() - 1 - s] {
        s += 1;
    }
    // Don't split a multi-char fold at either boundary.
    while p > 0 && ((p < nf.norm.len() && hay.map[idx + p - 1] == hay.map[idx + p]) || (p < nr.norm.len() && nr.map[p - 1] == nr.map[p])) {
        p -= 1;
    }
    while s > 0
        && ((s < nf.norm.len() && hay.map[idx + nf.norm.len() - s - 1] == hay.map[idx + nf.norm.len() - s])
            || (s < nr.norm.len() && nr.map[nr.norm.len() - s - 1] == nr.map[nr.norm.len() - s]))
    {
        s -= 1;
    }
    let mid_start = if p > 0 { hay.map[idx + p - 1] + 1 } else { hay.map[idx] };
    let mid_end = if s > 0 { hay.map[idx + nf.norm.len() - s] } else { flat_end };
    if mid_start > mid_end {
        return None;
    }
    if flat.text[mid_start..mid_end.min(flat.text.len())].contains(&'\n') {
        return None;
    }
    let mid_start_raw = if p < nr.norm.len() { nr.map[p] } else { rc.len() };
    let mid_end_raw = if s > 0 { nr.map[nr.norm.len() - s] } else { rc.len() };
    let replace: String = rc[mid_start_raw.min(rc.len())..mid_end_raw.max(mid_start_raw).min(rc.len())].iter().collect();
    if replace.is_empty() && mid_start == mid_end {
        return None;
    }
    Some(Hit { from: if mid_start < flat.pos.len() { flat.pos[mid_start] } else { end_pos(flat, mid_start) }, to: end_pos(flat, mid_end), replace, cursor_flat: flat_end })
}

fn locate_trimmed(flat: &Flat, hay: &Folded, fix: &RepairFix, cursor: usize) -> Option<Hit> {
    let fc: Vec<char> = fix.find.chars().collect();
    let rc: Vec<char> = fix.replace.chars().collect();
    let nf = fold_with_map(&fc, true);
    let nr = fold_with_map(&rc, true);
    if nf.norm.is_empty() {
        return None;
    }
    let mut p = 0;
    while p < nf.norm.len() && p < nr.norm.len() && nf.norm[p] == nr.norm[p] {
        p += 1;
    }
    let mut s = 0;
    while s < nf.norm.len() - p && s < nr.norm.len() - p && nf.norm[nf.norm.len() - 1 - s] == nr.norm[nr.norm.len() - 1 - s] {
        s += 1;
    }
    let mut lead = vec![0usize];
    let mut i = 1;
    while i <= p && lead.len() <= 3 {
        if nf.norm[i - 1] == ' ' {
            lead.push(i);
        }
        i += 1;
    }
    let mut tail = vec![nf.norm.len()];
    let mut j = nf.norm.len() as isize - 1;
    while j >= nf.norm.len() as isize - s as isize && tail.len() <= 3 {
        if nf.norm[j as usize] == ' ' {
            tail.push(j as usize);
        }
        j -= 1;
    }
    for total in 1..=4usize {
        for li in 0..=total {
            let ti = total - li;
            if li >= lead.len() || ti >= tail.len() {
                continue;
            }
            let (l, r) = (lead[li], tail[ti]);
            if r < l + 10 {
                continue;
            }
            let raw_find_l = nf.map[l];
            let raw_find_r = if r < nf.norm.len() { nf.map[r] } else { fc.len() };
            let keep_tail = nf.norm.len() - r;
            let raw_rep_l = if l < nr.norm.len() { nr.map[l] } else { rc.len() };
            let raw_rep_r_end = nr.norm.len().saturating_sub(keep_tail);
            let raw_rep_r = if raw_rep_r_end < nr.norm.len() { nr.map[raw_rep_r_end] } else { rc.len() };
            let find: String = fc[raw_find_l..raw_find_r.max(raw_find_l)].iter().collect();
            let replace: String = rc[raw_rep_l.min(rc.len())..raw_rep_r.max(raw_rep_l).min(rc.len())].iter().collect();
            if find.is_empty() || find == replace {
                continue;
            }
            if let Some(h) = locate_normalized(flat, hay, &RepairFix { find, replace }, cursor) {
                return Some(h);
            }
        }
    }
    None
}

pub struct LocateOut {
    pub located: Vec<Located>,
    pub skipped: usize,
    pub not_found: Vec<RepairFix>,
    pub overlapped: Vec<RepairFix>,
}

/// `locateFixes`: each fix is found sequentially (forward from the last
/// match, else anywhere), reduced to its differing middle, and mapped to a
/// non-overlapping range.
pub fn locate_fixes(flat: &Flat, fixes: &[RepairFix]) -> LocateOut {
    struct M {
        from: Pos,
        to: Pos,
        replace: String,
        fix: RepairFix,
    }
    let mut matched: Vec<M> = Vec::new();
    let mut not_found = Vec::new();
    let mut hay: Option<Folded> = None;
    let mut cursor = 0usize;
    for fix in fixes {
        let fc: Vec<char> = fix.find.chars().collect();
        let rc: Vec<char> = fix.replace.chars().collect();
        let idx = find_sub(&flat.text, &fc, cursor).or_else(|| find_sub(&flat.text, &fc, 0));
        let Some(idx) = idx else {
            let h = hay.get_or_insert_with(|| fold_with_map(&flat.text, true));
            match locate_normalized(flat, h, fix, cursor).or_else(|| locate_trimmed(flat, h, fix, cursor)) {
                Some(a) => {
                    cursor = a.cursor_flat;
                    matched.push(M { from: a.from, to: a.to, replace: a.replace, fix: fix.clone() });
                }
                None => not_found.push(fix.clone()),
            }
            continue;
        };
        let (fl, rl) = (fc.len(), rc.len());
        let mut p = 0;
        while p < fl && p < rl && fc[p] == rc[p] {
            p += 1;
        }
        let mut s = 0;
        while s < fl - p && s < rl - p && fc[fl - 1 - s] == rc[rl - 1 - s] {
            s += 1;
        }
        let (from_flat, to_flat) = (idx + p, idx + fl - s);
        let from = if from_flat < flat.pos.len() { flat.pos[from_flat] } else { end_pos(flat, from_flat) };
        let to = end_pos(flat, to_flat);
        cursor = idx + fl;
        matched.push(M { from, to, replace: rc[p..rl - s].iter().collect(), fix: fix.clone() });
    }
    matched.sort_by(|a, b| a.from.cmp(&b.from));
    let mut located: Vec<Located> = Vec::new();
    let mut overlapped = Vec::new();
    let mut last_to: Option<Pos> = None;
    let mut last_insert: Option<Pos> = None;
    for m in matched {
        if let Some(prev) = located.last() {
            if prev.from == m.from && prev.to == m.to && prev.replace == m.replace {
                continue;
            }
        }
        if last_to.is_some_and(|t| m.from < t) || (m.from == m.to && Some(m.from) == last_insert) {
            overlapped.push(m.fix);
            continue;
        }
        located.push(Located { from: m.from, to: m.to, replace: m.replace });
        last_to = Some(m.to);
        if m.from == m.to {
            last_insert = Some(m.from);
        }
    }
    LocateOut { skipped: not_found.len() + overlapped.len(), located, not_found, overlapped }
}

/// Apply located fixes to `doc`, high to low so each edit's positions stay
/// valid. A replacement that spans a paragraph break joins the paragraphs
/// (the hyphenation case); inserted text carries the marks it would get
/// typed there.
pub fn apply_located(doc: &mut Doc, located: &[Located]) {
    for l in located.iter().rev() {
        let marks = doc.paras.get(l.from.para).map(|p| p.marks_at(l.from.offset)).unwrap_or_default();
        if l.to > l.from {
            doc.delete(l.from, l.to);
        }
        if !l.replace.is_empty() {
            doc.insert_text(l.from, &l.replace, &marks);
        }
    }
}

/// Re-anchor a region-relative position at the region's current start.
pub fn translate(p: Pos, region_start: Pos) -> Pos {
    if p.para == 0 {
        Pos::new(region_start.para, region_start.offset + p.offset)
    } else {
        Pos::new(region_start.para + p.para, p.offset)
    }
}

// ------------------------------------------------------- repair formatting

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
pub enum TargetFlag {
    U,
    Em,
    B,
    I,
    Hl,
    Shd,
}

impl TargetFlag {
    fn parse(s: &str) -> Option<TargetFlag> {
        Some(match s {
            "u" => TargetFlag::U,
            "em" => TargetFlag::Em,
            "b" => TargetFlag::B,
            "i" => TargetFlag::I,
            "hl" => TargetFlag::Hl,
            "shd" => TargetFlag::Shd,
            _ => return None,
        })
    }
    fn name(self) -> &'static str {
        match self {
            TargetFlag::U => "u",
            TargetFlag::Em => "em",
            TargetFlag::B => "b",
            TargetFlag::I => "i",
            TargetFlag::Hl => "hl",
            TargetFlag::Shd => "shd",
        }
    }
}

const DEFAULT_HALF_POINTS: u32 = 22;

#[derive(Clone, Debug)]
pub struct RunInfo {
    /// Index into the card's block list.
    pub block: usize,
    /// Char offsets within the block's flat text.
    pub start: usize,
    pub end: usize,
    pub flags: BTreeSet<&'static str>,
    pub hl_color: Option<String>,
    pub shd_color: Option<String>,
    pub size_hp: u32,
}

#[derive(Clone, Debug)]
pub struct Signature {
    pub runs: usize,
    pub chars: usize,
    pub samples: Vec<String>,
}

#[derive(Clone, Debug)]
pub struct CardAnalysis {
    /// Paragraph index (region-relative) of each block.
    pub blocks: Vec<usize>,
    /// Per block: flat char index -> para char offset.
    pub char_pos: Vec<Vec<usize>>,
    pub texts: Vec<String>,
    pub runs: Vec<RunInfo>,
    pub signatures: BTreeMap<String, Signature>,
    pub has_plain_underline: bool,
    pub base_half_points: u32,
}

pub fn signature_key(flags: &BTreeSet<&'static str>) -> String {
    if flags.is_empty() { "plain".into() } else { flags.iter().copied().collect::<Vec<_>>().join("+") }
}

/// Body paragraphs in `paras[a..=b]`: plain text paragraphs that aren't a
/// cite paragraph (never headings, tags or cites).
pub fn collect_body_blocks(paras: &[Para]) -> Vec<usize> {
    paras.iter().enumerate().filter(|(_, p)| p.kind == Kind::Normal && !p.has_cite() && !p.text().trim().is_empty()).map(|(i, _)| i).collect()
}

/// One card at a time: blocks under the same tag group together; loose
/// paragraphs pool into one trailing group. `before` is the document
/// context so a region that starts mid-card still finds its tag.
pub fn group_blocks_by_card(doc: &Doc, blocks: &[usize]) -> Vec<Vec<usize>> {
    let mut by_card: Vec<(usize, Vec<usize>)> = Vec::new();
    let mut loose = Vec::new();
    for &b in blocks {
        let mut j = b;
        let head = loop {
            if j == 0 && doc.paras[0].kind != Kind::Tag {
                break None;
            }
            match doc.paras[j].kind {
                Kind::Tag => break Some(j),
                Kind::Normal | Kind::Undertag | Kind::Raw if j > 0 => j -= 1,
                _ => break None,
            }
        };
        match head {
            Some(h) => match by_card.iter_mut().find(|(k, _)| *k == h) {
                Some((_, v)) => v.push(b),
                None => by_card.push((h, vec![b])),
            },
            None => loose.push(b),
        }
    }
    let mut out: Vec<Vec<usize>> = by_card.into_iter().map(|(_, v)| v).collect();
    if !loose.is_empty() {
        out.push(loose);
    }
    out
}

fn run_flags(m: &Marks) -> BTreeSet<&'static str> {
    let mut f = BTreeSet::new();
    match m.evidence {
        Some(Evidence::Underline) => {
            f.insert("u");
        }
        Some(Evidence::Emphasis) => {
            f.insert("em");
        }
        Some(Evidence::Cite) => {
            f.insert("cite");
        }
        None => {}
    }
    if m.underline_direct {
        f.insert("du");
    }
    if m.bold {
        f.insert("b");
    }
    if m.italic {
        f.insert("i");
    }
    if m.highlight.is_some() {
        f.insert("hl");
    }
    if m.shading.is_some() {
        f.insert("shd");
    }
    f
}

/// `analyzeCard`: uniform-format runs plus the signature table.
pub fn analyze_card(doc: &Doc, group: &[usize]) -> CardAnalysis {
    let blocks = group.to_vec();
    let (mut char_pos, mut texts) = (Vec::new(), Vec::new());
    let mut raw: Vec<RunInfo> = Vec::new();
    for (bi, &pi) in blocks.iter().enumerate() {
        let p = &doc.paras[pi];
        let (mut map, mut text) = (Vec::new(), String::new());
        let (mut off, mut flat) = (0usize, 0usize);
        for r in &p.runs {
            let n = r.text.chars().count();
            if r.is_atom() || n == 0 {
                off += n;
                continue;
            }
            for k in 0..n {
                map.push(off + k);
            }
            text.push_str(&r.text);
            raw.push(RunInfo {
                block: bi,
                start: flat,
                end: flat + n,
                flags: run_flags(&r.marks),
                hl_color: r.marks.highlight.clone(),
                shd_color: r.marks.shading.clone(),
                size_hp: r.marks.size.filter(|s| *s > 0).unwrap_or(DEFAULT_HALF_POINTS),
            });
            off += n;
            flat += n;
        }
        char_pos.push(map);
        texts.push(text);
    }
    let mut size_chars: BTreeMap<u32, usize> = BTreeMap::new();
    let mut total = 0;
    for r in &raw {
        *size_chars.entry(r.size_hp).or_default() += r.end - r.start;
        total += r.end - r.start;
    }
    let mut base = DEFAULT_HALF_POINTS;
    if !size_chars.is_empty() {
        let big = size_chars.iter().filter(|(_, n)| **n as f64 >= total as f64 * 0.1).map(|(s, _)| *s).max();
        base = match big {
            Some(b) => b,
            None => *size_chars.iter().max_by_key(|(_, n)| **n).map(|(s, _)| s).unwrap(),
        };
    }
    for r in &mut raw {
        if r.size_hp < base {
            r.flags.insert("small");
        }
    }
    let mut runs: Vec<RunInfo> = Vec::new();
    for r in raw {
        if let Some(prev) = runs.last_mut() {
            if prev.block == r.block && prev.end == r.start && signature_key(&prev.flags) == signature_key(&r.flags) && prev.hl_color == r.hl_color && prev.shd_color == r.shd_color {
                prev.end = r.end;
                continue;
            }
        }
        runs.push(r);
    }
    let mut signatures: BTreeMap<String, Signature> = BTreeMap::new();
    for r in &runs {
        let s = signatures.entry(signature_key(&r.flags)).or_insert(Signature { runs: 0, chars: 0, samples: Vec::new() });
        s.runs += 1;
        s.chars += r.end - r.start;
        if s.samples.len() < 3 {
            let sample: String = texts[r.block].chars().skip(r.start).take(r.end - r.start).collect::<String>().trim().chars().take(48).collect();
            if sample.chars().count() >= 4 {
                s.samples.push(sample);
            }
        }
    }
    let has_plain_underline = runs.iter().any(|r| (r.flags.contains("u") || r.flags.contains("du")) && !r.flags.contains("b"));
    CardAnalysis { blocks, char_pos, texts, runs, signatures, has_plain_underline, base_half_points: base }
}

fn format_pt(hp: u32) -> String {
    let pt = hp as f64 / 2.0;
    if pt.fract() == 0.0 { format!("{}", pt as u32) } else { format!("{pt:.1}") }
}

pub fn build_facts(a: &CardAnalysis) -> Vec<String> {
    if a.runs.iter().any(|r| r.flags.contains("u") || r.flags.contains("du")) {
        return vec![if a.has_plain_underline {
            "This card HAS plain (non-bold) underlining \u{2014} bold+underline is a stand-out layer on top of it.".into()
        } else {
            "This card has NO plain (non-bold) underlining \u{2014} ALL underlined text is bold, so bold+underline IS the underline pass (there was no emphasis pass).".into()
        }];
    }
    let (mut small, mut base) = (0usize, 0usize);
    for r in &a.runs {
        let n = r.end - r.start;
        if r.flags.contains("small") { small += n } else { base += n }
    }
    if small > 0 && base > 0 {
        let pct = (small as f64 / (small + base) as f64 * 100.0).round() as u32;
        return vec![
            "This card has NO underlining at all \u{2014} it is SIZE-ENCODED (pattern 4): the underline pass was destroyed on import and survives only in font size.".into(),
            format!("Base size is {}pt; {pct}% of the body is shrunk below it (the \"small\" signatures). Per pattern 4, the BASE-SIZE signatures (those WITHOUT \"small\") are the text that was underlined \u{2192} give them u; the \"small\" signatures are unread \u{2192} target nothing. Do NOT underline the \"small\" text, even though it is the majority of the card.", format_pt(a.base_half_points)),
        ];
    }
    vec!["This card has NO underlining.".into()]
}

pub fn build_card_request(a: &CardAnalysis) -> String {
    let mut sigs: Vec<(&String, &Signature)> = a.signatures.iter().collect();
    sigs.sort_by(|x, y| y.1.chars.cmp(&x.1.chars));
    let table: Vec<String> = sigs
        .iter()
        .map(|(k, s)| format!("{k} \u{2014} {} run{}, {} chars \u{b7} samples: {}", s.runs, if s.runs == 1 { "" } else { "s" }, s.chars, s.samples.iter().map(|x| serde_json::to_string(x).unwrap()).collect::<Vec<_>>().join(", ")))
        .collect();
    format!("CARD TEXT:\n{}\n\nFORMATTING SIGNATURES:\n{}\n\nFACTS:\n- {}", a.texts.join("\n"), table.join("\n"), build_facts(a).join("\n- "))
}

#[derive(Clone, Debug, Default)]
pub struct FormatPlan {
    pub map: BTreeMap<String, Vec<TargetFlag>>,
    pub exceptions: Vec<(String, Vec<TargetFlag>)>,
}

fn normalize_target(v: &Value) -> Option<Vec<TargetFlag>> {
    let arr = v.as_array()?;
    let mut out: Vec<TargetFlag> = Vec::new();
    for x in arr {
        for part in x.as_str()?.split('+') {
            let f = part.trim().to_lowercase();
            if f.is_empty() {
                continue;
            }
            let t = TargetFlag::parse(&f)?;
            if !out.contains(&t) {
                out.push(t);
            }
        }
    }
    Some(out)
}

/// `parseFormatResponse`: unknown signatures and bad flags are dropped and
/// reported; existing emphasis is never stripped by a blanket rule.
pub fn parse_format_response(text: &str, known: &BTreeSet<String>) -> Result<(FormatPlan, Vec<String>, Vec<String>), String> {
    let (Some(a), Some(b)) = (text.find('{'), text.rfind('}')) else { return Err("Formatting response had no JSON object.".into()) };
    if b <= a {
        return Err("Formatting response had no JSON object.".into());
    }
    let raw = &text[a..=b];
    let parsed: Value = match serde_json::from_str(raw) {
        Ok(v) => v,
        Err(e) => match serde_json::from_str(&salvage_json(raw)) {
            Ok(v) => v,
            Err(_) => extract_json_objects(&salvage_json(raw))
                .iter()
                .filter_map(|c| serde_json::from_str::<Value>(c).ok())
                .find(|o| o["map"].is_object())
                .ok_or_else(|| format!("Formatting response was not valid JSON: {e}"))?,
        },
    };
    let (mut dropped, mut plan) = (Vec::new(), FormatPlan::default());
    if let Some(m) = parsed["map"].as_object() {
        for (k, v) in m {
            if !known.contains(k) {
                dropped.push(format!("unknown signature {k:?}"));
                continue;
            }
            match normalize_target(v) {
                Some(t) => {
                    plan.map.insert(k.clone(), t);
                }
                None => dropped.push(format!("invalid target {v} for {k:?}")),
            }
        }
    }
    if let Some(ex) = parsed["exceptions"].as_array() {
        for e in ex {
            match (e["text"].as_str(), normalize_target(&e["format"])) {
                (Some(t), Some(f)) if t.trim().chars().count() >= 3 => plan.exceptions.push((t.to_string(), f)),
                _ => dropped.push("invalid exception entry".into()),
            }
        }
    }
    let mut warnings = Vec::new();
    let keys: Vec<String> = plan.map.keys().cloned().collect();
    for k in keys {
        let sig: Vec<&str> = if k == "plain" { vec![] } else { k.split('+').collect() };
        let target = plan.map[&k].clone();
        if sig.contains(&"em") && !target.contains(&TargetFlag::Em) {
            let mut fixed = vec![TargetFlag::Em];
            fixed.extend(target.iter().copied().filter(|t| *t != TargetFlag::U && *t != TargetFlag::Em));
            warnings.push(format!("plan stripped em from \"{k}\" \u{2014} emphasis preserved as [{}]", fixed.iter().map(|t| t.name()).collect::<Vec<_>>().join(",")));
            plan.map.insert(k, fixed);
        }
    }
    Ok((plan, dropped, warnings))
}

fn target_equals(flags: &BTreeSet<&'static str>, target: &[TargetFlag]) -> bool {
    let eff: Vec<&&str> = flags.iter().filter(|f| **f != "small").collect();
    eff.len() == target.len() && eff.iter().all(|f| target.iter().any(|t| t.name() == **f))
}

fn rewrite(doc: &mut Doc, a: &CardAnalysis, block: usize, s: usize, e: usize, target: &[TargetFlag], hl: Option<&String>, shd: Option<&String>) -> Option<(Pos, Pos)> {
    let map = &a.char_pos[block];
    if e <= s || s >= map.len() {
        return None;
    }
    let para = a.blocks[block];
    let (from, to) = (Pos::new(para, map[s]), Pos::new(para, map[e.min(map.len()) - 1] + 1));
    let (hl, shd) = (hl.cloned().unwrap_or_else(|| "yellow".into()), shd.cloned().unwrap_or_else(|| "D2D2D2".into()));
    doc.apply_marks(from, to, |m| {
        m.evidence = None;
        m.underline_direct = false;
        m.bold = false;
        m.italic = false;
        m.highlight = None;
        m.shading = None;
        for t in target {
            match t {
                TargetFlag::U => {
                    if m.evidence != Some(Evidence::Emphasis) {
                        m.evidence = Some(Evidence::Underline)
                    }
                }
                TargetFlag::Em => m.evidence = Some(Evidence::Emphasis),
                TargetFlag::B => m.bold = true,
                TargetFlag::I => m.italic = true,
                TargetFlag::Hl => m.highlight = Some(hl.clone()),
                TargetFlag::Shd => m.shading = Some(shd.clone()),
            }
        }
    });
    Some((from, to))
}

/// `applyFormatPlan`: the touched ranges. Formatting only, so every card
/// can ride in one edit.
pub fn apply_format_plan(doc: &mut Doc, a: &CardAnalysis, plan: &FormatPlan) -> Vec<(Pos, Pos)> {
    let mut touched = Vec::new();
    for r in &a.runs {
        let Some(target) = plan.map.get(&signature_key(&r.flags)) else { continue };
        if target_equals(&r.flags, target) {
            continue;
        }
        if let Some(t) = rewrite(doc, a, r.block, r.start, r.end, target, r.hl_color.as_ref(), r.shd_color.as_ref()) {
            touched.push(t);
        }
    }
    for (frag, format) in &plan.exceptions {
        let fc: Vec<char> = frag.chars().collect();
        for bi in 0..a.texts.len() {
            let text: Vec<char> = a.texts[bi].chars().collect();
            let mut at = 0;
            while let Some(idx) = find_sub(&text, &fc, at) {
                let run = a.runs.iter().find(|r| r.block == bi && r.start <= idx && idx < r.end);
                if let Some(t) = rewrite(doc, a, bi, idx, idx + fc.len(), format, run.and_then(|r| r.hl_color.as_ref()), run.and_then(|r| r.shd_color.as_ref())) {
                    touched.push(t);
                }
                at = idx + fc.len();
            }
        }
    }
    touched
}

#[cfg(test)]
mod tests {
    use super::*;

    fn doc(t: &[&str]) -> Doc {
        Doc::new(t.iter().map(|s| Para::text_para(Kind::Normal, s)).collect())
    }

    fn fixed(text: &[&str], fixes: &[(&str, &str)]) -> Vec<String> {
        let mut d = doc(text);
        let flat = flatten(&d.paras);
        let fx: Vec<RepairFix> = fixes.iter().map(|(a, b)| RepairFix { find: (*a).into(), replace: (*b).into() }).collect();
        let out = locate_fixes(&flat, &fx);
        apply_located(&mut d, &out.located);
        d.paras.iter().map(|p| p.text()).collect()
    }

    #[test]
    fn json_slips_are_salvaged() {
        let r = parse_repair_response("```json\n{\"fixes\":[{\"find\":\"he said \"hi\" now\",\"replace\":\"he said 'hi' now\"}]}\n```").unwrap();
        assert_eq!(r.len(), 1);
        assert_eq!(r[0].find, "he said \"hi\" now");
        let r = parse_repair_response("{\"fixes\":[{\"find\":\"a\",\"replace\":\"b\"}]} {\"fixes\":[{\"find\":\"c\",\"replace\":\"d\"}]}").unwrap();
        assert_eq!(r.len(), 2);
        assert!(parse_repair_response("nope").is_err());
        // No-ops and empty finds are dropped.
        assert!(parse_repair_response("{\"fixes\":[{\"find\":\"a\",\"replace\":\"a\"},{\"find\":\"\",\"replace\":\"b\"}]}").unwrap().is_empty());
    }

    #[test]
    fn fixes_edit_only_their_differing_middle() {
        let out = fixed(&["the quick brownfox jumps", "and thisis it"], &[("brownfox jumps", "brown fox jumps"), ("thisis", "this is")]);
        assert_eq!(out, vec!["the quick brown fox jumps", "and this is it"]);
    }

    #[test]
    fn a_hyphenation_split_across_paragraphs_joins() {
        let out = fixed(&["we need more re-", "search here"], &[("re-\nsearch", "research")]);
        assert_eq!(out, vec!["we need more research here"]);
    }

    #[test]
    fn a_miss_on_quotes_and_case_still_places() {
        // The doc has curly quotes and a capital the model didn't echo.
        let out = fixed(&["In \u{201C}much\u{201D} of the world, a ligature \u{FB01}rst teh case"], &[("in \"much\" of the world", "in \"much\" of the world"), ("first teh case", "first the case")]);
        assert_eq!(out, vec!["In \u{201C}much\u{201D} of the world, a ligature \u{FB01}rst the case"]);
    }

    #[test]
    fn overlapping_fixes_keep_the_earlier() {
        let mut d = doc(&["abcdef"]);
        let flat = flatten(&d.paras);
        let out = locate_fixes(&flat, &[RepairFix { find: "abc".into(), replace: "xyz".into() }, RepairFix { find: "bcd".into(), replace: "qrs".into() }]);
        assert_eq!(out.located.len(), 1);
        assert_eq!(out.skipped, 1);
        apply_located(&mut d, &out.located);
        assert_eq!(d.paras[0].text(), "xyzdef");
    }

    #[test]
    fn exotic_spaces_fold_and_invisibles_drop() {
        let d = doc(&["a\u{2007}b\u{AD}c\u{200B}\u{A0}d"]);
        let f = exotic_whitespace_fixes(&d.paras);
        let mut d2 = d.clone();
        apply_located(&mut d2, &f);
        assert_eq!(d2.paras[0].text(), "a bc d");
    }

    #[test]
    fn region_positions_translate_to_the_live_start() {
        assert_eq!(translate(Pos::new(0, 3), Pos::new(5, 10)), Pos::new(5, 13));
        assert_eq!(translate(Pos::new(2, 3), Pos::new(5, 10)), Pos::new(7, 3));
    }

    fn marked_para(runs: Vec<(&str, Marks)>) -> Para {
        Para::new(Kind::Normal, runs.into_iter().map(|(t, m)| Run::new(t, m)).collect())
    }

    #[test]
    fn signatures_facts_and_the_plan_apply() {
        let bu = Marks { bold: true, evidence: Some(Evidence::Underline), ..Default::default() };
        let plain_u = Marks { evidence: Some(Evidence::Underline), ..Default::default() };
        let mut d = Doc::new(vec![Para::text_para(Kind::Tag, "A tag"), marked_para(vec![("underlined words here ", plain_u), ("bold underlined words", bu), (" and some plain text", Marks::default())])]);
        let blocks = collect_body_blocks(&d.paras);
        assert_eq!(blocks, vec![1]);
        let groups = group_blocks_by_card(&d, &blocks);
        assert_eq!(groups.len(), 1);
        let a = analyze_card(&d, &groups[0]);
        assert!(a.has_plain_underline);
        assert_eq!(a.signatures.len(), 3);
        assert!(build_card_request(&a).contains("b+u"));
        let known: BTreeSet<String> = a.signatures.keys().cloned().collect();
        let (plan, dropped, _) = parse_format_response("{\"map\":{\"b+u\":[\"em\"],\"u\":[\"u\"],\"plain\":[],\"zzz\":[\"u\"]}}", &known).unwrap();
        assert_eq!(dropped.len(), 1);
        let touched = apply_format_plan(&mut d, &a, &plan);
        assert_eq!(touched.len(), 1, "only the bold underline changes");
        let em: String = d.paras[1].runs.iter().filter(|r| r.marks.evidence == Some(Evidence::Emphasis)).map(|r| r.text.as_str()).collect();
        assert_eq!(em, "bold underlined words");
        assert!(d.paras[1].runs.iter().all(|r| !r.marks.bold));
    }

    #[test]
    fn existing_emphasis_is_never_stripped_by_the_plan() {
        let known: BTreeSet<String> = ["em+hl".to_string()].into_iter().collect();
        let (plan, _, warn) = parse_format_response("{\"map\":{\"em+hl\":[\"u\",\"hl\"]}}", &known).unwrap();
        assert_eq!(plan.map["em+hl"], vec![TargetFlag::Em, TargetFlag::Hl]);
        assert_eq!(warn.len(), 1);
    }

    #[test]
    fn size_encoded_cards_say_so() {
        let big = Marks { size: Some(22), ..Default::default() };
        let small = Marks { size: Some(8), ..Default::default() };
        let d = Doc::new(vec![marked_para(vec![("kept words here ", big), ("shrunk connective text goes on and on and on", small)])]);
        let a = analyze_card(&d, &[0]);
        assert_eq!(a.base_half_points, 22);
        let facts = build_facts(&a);
        assert!(facts[0].contains("SIZE-ENCODED"));
        assert!(facts[1].contains("Base size is 11pt"));
    }
}
