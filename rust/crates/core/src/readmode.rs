//! Read mode's display rules (`read-mode-rules.ts` + `read-mode-plugin.ts`):
//! which runs of a paragraph stay visible. Display-only: the document is
//! never touched. The paged flow that fuses a card's body paragraphs is
//! not part of this module.

use crate::edit::is_marker_run;
use crate::export::bold_cite;
use crate::model::{Evidence, Kind, Para};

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
}

impl Default for ReadOpts {
    fn default() -> Self {
        ReadOpts { keep_entire_cite: false, bold_cites: true, show_undertags: false, show_background: false }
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
    let kept = |r: &crate::model::Run| {
        r.is_atom()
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

#[cfg(test)]
mod tests {
    use super::*;
    use crate::model::{Marks, Run};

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
}
