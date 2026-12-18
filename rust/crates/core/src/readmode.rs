//! Read mode's display rules (`read-mode-rules.ts` + `read-mode-plugin.ts`):
//! which runs of a paragraph stay visible. Display-only: the document is
//! never touched. The paged flow that fuses a card's body paragraphs is
//! not part of this module.

use crate::edit::is_marker_run;
use crate::export::bold_cite;
use crate::model::{Evidence, Kind, Marks, Para, Run};

#[derive(Clone, Copy, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
#[serde(default)]
pub struct ReadOpts {
    /// "Keep entire cite": a cite paragraph with anything read aloud shows whole.
    pub keep_entire_cite: bool,
    /// Treat hand-bolded text in the cite slot as a cite.
    pub bold_cites: bool,
    /// Show every undertag paragraph whole.
    pub show_undertags: bool,
    /// Keep background-colored (shaded) text visible.
    pub show_background: bool,
    /// "Preserve paragraph integrity": Convert Cards to Read Mode keeps each
    /// body paragraph with audible text on its own line instead of flowing.
    pub paragraph_integrity: bool,
}

impl Default for ReadOpts {
    fn default() -> Self {
        ReadOpts { keep_entire_cite: false, bold_cites: true, show_undertags: false, show_background: false, paragraph_integrity: false }
    }
}

/// For paragraph `i` of `paras`, one flag per run: true = read mode hides it.
/// Headings, tags, analytics and tables are always shown whole.
pub fn hidden_runs(paras: &[Para], i: usize, o: &ReadOpts) -> Vec<bool> {
    let p = &paras[i];
    let none = vec![false; p.runs.len()];
    match p.kind {
        Kind::Pocket | Kind::Hat | Kind::Block | Kind::Tag | Kind::Analytic | Kind::Raw => return none,
        Kind::Undertag if o.show_undertags => return none,
        _ => {}
    }
    let cite_para = p.kind == Kind::Normal && p.has_cite();
    let prev = (i > 0).then(|| &paras[i - 1]);
    let bold = o.bold_cites && bold_cite(p, prev);
    // Pictures are hidden (`.pmd-read-mode img { display: none }`); a
    // footnote's number stays.
    let kept = |r: &crate::model::Run| {
        r.note.is_some()
            || r.marks.is_highlighted()
            || (cite_para && r.marks.evidence == Some(Evidence::Cite))
            || (bold && r.marks.bold)
            || (o.show_background && r.marks.shading.is_some())
            || is_marker_run(r)
    };
    let flags: Vec<bool> = p.runs.iter().map(|r| !kept(r)).collect();
    if cite_para && o.keep_entire_cite && p.runs.iter().any(|r| !r.is_atom() && kept(r)) {
        return none;
    }
    flags
}

/// Collects audible text (`AudibleInlineBuilder`): whitespace collapses to one
/// space, and a hidden stretch between kept ones leaves an unmarked space.
#[derive(Default)]
struct Audible {
    runs: Vec<Run>,
    pending: Option<Marks>,
}

impl Audible {
    fn break_run(&mut self) {
        if !self.runs.is_empty() {
            self.pending = Some(Marks::default());
        }
    }
    fn add(&mut self, p: &Para, hidden: &[bool]) {
        for (ri, r) in p.runs.iter().enumerate() {
            if r.is_atom() || hidden.get(ri).copied().unwrap_or(false) {
                self.break_run();
                continue;
            }
            let mut tok = String::new();
            let mut ws = false;
            let mut toks: Vec<(String, bool)> = Vec::new();
            for c in r.text.chars() {
                if !tok.is_empty() && c.is_whitespace() != ws {
                    toks.push((std::mem::take(&mut tok), ws));
                }
                ws = c.is_whitespace();
                tok.push(c);
            }
            if !tok.is_empty() {
                toks.push((tok, ws));
            }
            for (t, is_ws) in toks {
                if is_ws {
                    if !self.runs.is_empty() {
                        self.pending = Some(r.marks.clone());
                    }
                    continue;
                }
                if !self.runs.is_empty() {
                    if let Some(m) = self.pending.take() {
                        self.runs.push(Run { text: " ".into(), marks: m, image: None, note: None });
                    }
                }
                self.pending = None;
                self.runs.push(Run { text: t, marks: r.marks.clone(), image: None, note: None });
            }
        }
        self.break_run();
    }
}

/// Convert Cards to Read Mode: the cards starting at `starts` (Tag
/// paragraphs) are rewritten to just the text read mode shows. Returns how
/// many changed. Tables inside a card are dropped.
pub fn convert_cards(doc: &mut crate::model::Doc, starts: &[usize], o: &ReadOpts) -> usize {
    let mut starts: Vec<usize> = starts.iter().copied().filter(|&s| doc.paras.get(s).is_some_and(|p| p.kind == Kind::Tag)).collect();
    starts.sort_unstable();
    starts.dedup();
    let n = starts.len();
    for &s in starts.iter().rev() {
        let range = doc.card_range(s);
        let mut out: Vec<Para> = Vec::new();
        let mut tag = doc.paras[s].clone();
        tag.runs.retain(|r| r.image.is_none());
        out.push(tag);
        let mut body = Audible::default();
        let flush = |body: &mut Audible, out: &mut Vec<Para>| {
            let b = std::mem::take(body);
            if !b.runs.is_empty() {
                out.push(Para::new(Kind::Normal, b.runs));
            }
        };
        for i in range.start + 1..range.end {
            let p = &doc.paras[i];
            let hid = hidden_runs(&doc.paras, i, o);
            match p.kind {
                Kind::Undertag => {
                    let mut k = Audible::default();
                    k.add(p, &hid);
                    if !k.runs.is_empty() {
                        flush(&mut body, &mut out);
                        let mut q = p.clone();
                        q.runs = k.runs;
                        out.push(q);
                    }
                }
                Kind::Normal if p.has_cite() => {
                    let mut k = Audible::default();
                    k.add(p, &hid);
                    if !k.runs.is_empty() {
                        flush(&mut body, &mut out);
                        let mut q = p.clone();
                        q.runs = k.runs;
                        out.push(q);
                    }
                }
                Kind::Normal => {
                    if !o.paragraph_integrity {
                        body.add(p, &hid);
                    } else {
                        let mut one = Audible::default();
                        one.add(p, &hid);
                        if !one.runs.is_empty() {
                            flush(&mut body, &mut out);
                            out.push(Para::new(Kind::Normal, one.runs));
                        }
                    }
                }
                _ => {}
            }
        }
        flush(&mut body, &mut out);
        for q in &mut out {
            q.normalize();
        }
        doc.paras.splice(range, out);
    }
    n
}

#[cfg(test)]
mod tests {
    use super::*;

    fn run(t: &str, f: impl Fn(&mut Marks)) -> Run {
        let mut m = Marks::default();
        f(&mut m);
        Run { text: t.into(), marks: m, image: None, note: None }
    }

    #[test]
    fn body_keeps_only_highlight() {
        let ps = vec![
            Para::new(Kind::Tag, vec![run("t", |_| {})]),
            Para::new(Kind::Normal, vec![run("a", |_| {}), run("b", |m| m.highlight = Some("cyan".into())), run("c", |m| m.highlight = Some("none".into()))]),
        ];
        assert_eq!(hidden_runs(&ps, 0, &ReadOpts::default()), vec![false]);
        assert_eq!(hidden_runs(&ps, 1, &ReadOpts::default()), vec![true, false, true]);
    }

    #[test]
    fn cite_keeps_cite_runs_and_whole_with_the_setting() {
        let ps = vec![
            Para::new(Kind::Tag, vec![run("t", |_| {})]),
            Para::new(Kind::Normal, vec![run("Smith 24", |m| m.evidence = Some(Evidence::Cite)), run(" rest", |_| {})]),
        ];
        assert_eq!(hidden_runs(&ps, 1, &ReadOpts::default()), vec![false, true]);
        let o = ReadOpts { keep_entire_cite: true, ..Default::default() };
        assert_eq!(hidden_runs(&ps, 1, &o), vec![false, false]);
    }

    #[test]
    fn undertags_hide_until_shown_and_bold_cites_keep_bold() {
        let ps = vec![
            Para::new(Kind::Tag, vec![run("t", |_| {})]),
            Para::new(Kind::Undertag, vec![run("u", |_| {})]),
            Para::new(Kind::Normal, vec![run("x", |_| {})]),
        ];
        assert_eq!(hidden_runs(&ps, 1, &ReadOpts::default()), vec![true]);
        assert_eq!(hidden_runs(&ps, 1, &ReadOpts { show_undertags: true, ..Default::default() }), vec![false]);
        let ps = vec![
            Para::new(Kind::Tag, vec![run("t", |_| {})]),
            Para::new(Kind::Normal, vec![run("Doe 2020", |m| m.bold = true), run(" filler", |_| {})]),
        ];
        assert_eq!(hidden_runs(&ps, 1, &ReadOpts::default()), vec![false, true]);
        assert_eq!(hidden_runs(&ps, 1, &ReadOpts { bold_cites: false, ..Default::default() }), vec![true, true]);
    }

    #[test]
    fn convert_flows_audible_body_and_keeps_cite_and_integrity() {
        let hl = |m: &mut Marks| m.highlight = Some("cyan".into());
        let mk = || {
            crate::model::Doc::new(vec![
                Para::new(Kind::Tag, vec![run("tag", |_| {})]),
                Para::new(Kind::Normal, vec![run("Smith 24", |m| m.evidence = Some(Evidence::Cite)), run(" junk", |_| {})]),
                Para::new(Kind::Normal, vec![run("a ", |_| {}), run("one", hl), run(" b ", |_| {}), run("two", hl)]),
                Para::new(Kind::Normal, vec![run("three", hl)]),
                Para::new(Kind::Block, vec![run("next", |_| {})]),
            ])
        };
        let mut d = mk();
        assert_eq!(convert_cards(&mut d, &[0], &ReadOpts::default()), 1);
        let t: Vec<String> = d.paras.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(t, vec!["tag", "Smith 24", "one two three", "next"]);
        let mut d = mk();
        convert_cards(&mut d, &[0], &ReadOpts { paragraph_integrity: true, keep_entire_cite: true, ..Default::default() });
        let t: Vec<String> = d.paras.iter().map(|p| p.runs.iter().map(|r| r.text.as_str()).collect()).collect();
        assert_eq!(t, vec!["tag", "Smith 24 junk", "one two", "three", "next"]);
    }
}
