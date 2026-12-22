//! What outside apps may do to a document over the local bridge
//! (`external-insert.ts`, `external-replace.ts`, `external-insert-after.ts`,
//! `cite-token-match.ts`). Everything here works on the document alone; the
//! app's bridge decides who may call it.

use crate::learn::{build_anchor, flatten};
use crate::model::{new_heading_id, Doc, Evidence, Kind, Marks, Para, Run};
use crate::plugin_extract::{heading_range, mint_token, resolve_exact, Source};
use crate::{Pos, Selection};

/// The most HTML an insert may carry.
pub const HTML_MAX_BYTES: usize = 2 * 1024 * 1024;

/// What an insert did: the selection after it, and the headings it made.
#[derive(Debug, PartialEq)]
pub struct Inserted {
    pub sel: Selection,
    pub headings: Vec<usize>,
}

/// The outline level a role asks for. Body-like roles have none.
fn heading_role(role: &str) -> Option<Kind> {
    Some(match role {
        "pocket" => Kind::Pocket,
        "hat" => Kind::Hat,
        "block" => Kind::Block,
        "tag" => Kind::Tag,
        "analytic" => Kind::Analytic,
        _ => return None,
    })
}

fn lines(text: &str) -> Vec<String> {
    text.replace("\r\n", "\n").replace('\r', "\n").split('\n').map(str::to_string).collect()
}

fn plain(kind: Kind, text: &str) -> Para {
    Para::new(kind, if text.is_empty() { Vec::new() } else { vec![Run::plain(text)] })
}

/// `buildExternalInsertTransaction`: a heading per line at the nearest
/// outline slot, plain text at the caret, or body paragraphs at the caret.
/// `after_section` is the user's "insert after this section" setting.
pub fn insert(doc: &mut Doc, sel: Selection, text: &str, role: &str, new_paragraph: bool, cite_tokens: &[String], after_section: bool) -> Inserted {
    let lines = lines(text);
    if let Some(kind) = heading_role(role) {
        let paras: Vec<Para> = lines.iter().map(|l| plain(kind, l)).collect();
        let (sel, at) = insert_at_slot(doc, sel, &paras, after_section);
        return Inserted { sel, headings: (at..at + paras.len()).collect() };
    }
    let at = if sel.is_empty() { doc.clamp(sel.head) } else { doc.delete(sel.from(), sel.to()) };
    if !new_paragraph {
        let marks = if doc.paras[at.para].kind == Kind::Raw { Marks::default() } else { doc.paras[at.para].marks_at(at.offset).for_typing() };
        let end = doc.insert_text(at, text, &marks);
        return Inserted { sel: Selection::caret(end), headings: Vec::new() };
    }
    let mut paras: Vec<Para> = lines.iter().map(|l| plain(Kind::Normal, l)).collect();
    if role == "cite" {
        mark_cite_tokens(&mut paras[0], cite_tokens);
    }
    Inserted { sel: Selection::caret(insert_bodies(doc, at, paras)), headings: Vec::new() }
}

/// `buildExternalRichInsertTransaction`: CardMirror's own HTML, or any other.
/// None when it holds nothing usable, and the caller inserts the text.
pub fn insert_html(doc: &mut Doc, sel: Selection, html: &str, new_paragraph: bool, after_section: bool) -> Option<Inserted> {
    if html.is_empty() || html.len() > HTML_MAX_BYTES {
        return None;
    }
    let (paras, inline) = crate::html_paste::convert_schema(html);
    if paras.is_empty() || paras.iter().all(|p| p.kind != Kind::Raw && p.is_empty()) {
        return None;
    }
    if !inline {
        let (sel, _) = insert_at_slot(doc, sel, &paras, after_section);
        return Some(Inserted { sel, headings: Vec::new() });
    }
    let at = if sel.is_empty() { doc.clamp(sel.head) } else { doc.delete(sel.from(), sel.to()) };
    let end = if new_paragraph { insert_bodies(doc, at, paras) } else { doc.insert_slice(at, &paras) };
    Some(Inserted { sel: Selection::caret(end), headings: Vec::new() })
}

/// Whole paragraphs where a drag would drop them, never splitting the card
/// the caret is in. The caret stays on the text it was on. Also returns the
/// first new paragraph.
fn insert_at_slot(doc: &mut Doc, sel: Selection, paras: &[Para], after_section: bool) -> (Selection, usize) {
    let head = doc.clamp(sel.head);
    // A blank document's one empty line is replaced, not left above.
    if doc.paras.len() == 1 && doc.paras[0].kind == Kind::Normal && doc.paras[0].is_empty() {
        let end = doc.insert_blocks(Pos::new(0, 0), paras);
        return (Selection::caret(end), 0);
    }
    let at = doc.insert_slot(head, paras, after_section).unwrap_or_else(|| {
        // One body paragraph: the nearer edge of the one at the caret, and
        // never above a heading, which would leave its card.
        let cur = &doc.paras[head.para];
        head.para + usize::from(cur.kind.is_heading() || head.offset * 2 > cur.len())
    });
    doc.insert_blocks_before(at, paras);
    let shift = |p: Pos| if p.para >= at { Pos::new(p.para + paras.len(), p.offset) } else { p };
    (Selection { anchor: shift(sel.anchor), head: shift(sel.head) }, at)
}

/// "Return, then paste as plain text": the new paragraphs start on a line of
/// their own and what followed the caret joins the last one.
fn insert_bodies(doc: &mut Doc, at: Pos, mut paras: Vec<Para>) -> Pos {
    let n = paras.len();
    let cur = &mut doc.paras[at.para];
    for p in &mut paras {
        p.zone = cur.zone;
        p.touch();
    }
    let end_offset = paras[n - 1].len();
    if cur.kind == Kind::Raw {
        doc.paras.splice(at.para + 1..at.para + 1, paras);
        return Pos::new(at.para + n, end_offset);
    }
    // At the start of body text (or in an empty heading that can go) nothing
    // of the old line is left to keep. A tag stays: its card needs it.
    let whole = at.offset == 0
        && match cur.kind {
            Kind::Normal | Kind::Undertag => true,
            Kind::Pocket | Kind::Hat | Kind::Block => cur.is_empty(),
            _ => false,
        };
    let i = cur.split_at(at.offset);
    let tail = cur.runs.split_off(i);
    cur.normalize();
    cur.touch();
    paras[n - 1].runs.extend(tail);
    paras[n - 1].normalize();
    let first = if whole {
        doc.paras.splice(at.para..=at.para, paras);
        at.para
    } else {
        doc.paras.splice(at.para + 1..at.para + 1, paras);
        at.para + 1
    };
    Pos::new(first + n - 1, end_offset)
}

/// `foldForTokenMatch`: case and typography, one character to one.
fn fold(s: &str) -> Vec<char> {
    s.chars()
        .map(|c| match c {
            '\u{2018}' | '\u{2019}' | '\u{02BC}' => '\'',
            '\u{201C}' | '\u{201D}' => '"',
            '\u{2013}' | '\u{2014}' | '\u{2212}' => '-',
            '\u{A0}' => ' ',
            c => {
                let mut l = c.to_lowercase();
                match (l.next(), l.next()) {
                    (Some(one), None) => one,
                    _ => c,
                }
            }
        })
        .collect()
}

/// `markCiteTokensInText`: the sender says which words are the cite's name
/// and date. One that isn't there marks nothing.
fn mark_cite_tokens(p: &mut Para, tokens: &[String]) {
    let text = fold(&p.text());
    let edge = |c: &char| c.is_whitespace() || ".,;:'\"()".contains(*c);
    for token in tokens {
        let whole = fold(token);
        let a = whole.iter().position(|c| !edge(c)).unwrap_or(whole.len());
        let b = whole.iter().rposition(|c| !edge(c)).map_or(a, |b| b + 1);
        for needle in [&whole[..], &whole[a..b]] {
            if needle.is_empty() || needle.len() > text.len() {
                continue;
            }
            let (mut k, mut found) = (0, false);
            while k + needle.len() <= text.len() {
                if &text[k..k + needle.len()] == needle {
                    let i = p.split_at(k);
                    let j = p.split_at(k + needle.len());
                    p.runs[i..j].iter_mut().for_each(|r| r.marks.evidence = Some(Evidence::Cite));
                    k += needle.len();
                    found = true;
                } else {
                    k += 1;
                }
            }
            if found {
                break;
            }
        }
    }
    p.normalize();
}

/// Text an outside app may write to or beside: what a plugin can take from
/// the document. Card text and loose paragraphs are the user's evidence.
fn writable(doc: &Doc, i: usize) -> bool {
    let p = &doc.paras[i];
    p.kind.is_heading() || p.kind == Kind::Undertag || (p.kind == Kind::Normal && p.has_cite())
}

/// The paragraph a token names, if an outside app may write there.
pub fn target(doc: &Doc, s: &Source) -> Result<usize, &'static str> {
    let i = resolve_exact(doc, s).ok_or("not-found")?;
    if writable(doc, i) { Ok(i) } else { Err("body-text") }
}

/// A token for the whole of paragraph `i`, scoped like the one it came from.
pub fn token_for(doc: &Doc, i: usize, doc_id: &str, doc_title: &str, scope: Option<String>) -> String {
    let p = &doc.paras[i];
    let own = p.kind.is_heading().then(|| p.id.clone()).flatten();
    let anchor = (p.len() > 0).then(|| build_anchor(&flatten(doc), Pos::new(i, 0), Pos::new(i, p.len())));
    mint_token(&Source { doc_id: doc_id.into(), doc_title: doc_title.into(), scope_id: own.clone().or(scope), heading_id: own, anchor })
}

/// `buildExternalReplaceTransaction`: make paragraph `i` read `text`,
/// changing only the characters that differ, so formatting the sender knows
/// nothing about stays. Pictures and note marks are stepped over. Returns
/// where the change was: (start, characters removed, characters added).
pub fn replace_line(doc: &mut Doc, i: usize, text: &str) -> (usize, usize, usize) {
    let p = &mut doc.paras[i];
    // The line's text, and where each of its characters sits.
    let mut old: Vec<(char, usize)> = Vec::new();
    let mut at = 0;
    for r in &p.runs {
        for c in r.text.chars() {
            if !r.is_atom() {
                old.push((c, at));
            }
            at += 1;
        }
    }
    let new: Vec<char> = text.chars().collect();
    let prefix = old.iter().zip(&new).take_while(|(a, b)| a.0 == **b).count();
    let room = old.len().min(new.len()) - prefix;
    let suffix = old.iter().rev().zip(new.iter().rev()).take(room).take_while(|(a, b)| a.0 == **b).count();
    let middle: String = new[prefix..new.len() - suffix].iter().collect();
    let a = if prefix > 0 { old[prefix - 1].1 + 1 } else { 0 };
    let b = if prefix + suffix == old.len() {
        a // Nothing goes: an insertion.
    } else if suffix > 0 {
        old[old.len() - suffix].1
    } else {
        at
    };
    if a == b && middle.is_empty() {
        return (a, 0, 0);
    }
    // The marks typing there would have: those of the first character
    // replaced, else those before the spot.
    let marks = p.marks_at(if b > a { a + 1 } else { a }).for_typing();
    let (x, y) = (p.split_at(a), p.split_at(b));
    p.runs.drain(x..y);
    let added = middle.chars().count();
    if added > 0 {
        p.runs.insert(x, Run::new(middle, marks));
    }
    p.normalize();
    p.touch();
    (a, b - a, added)
}

/// `buildExternalInsertAfterTransaction`: a new line of the same kind after
/// paragraph `i`, or after its whole card when it is a tag or an analytic.
/// Returns the new paragraph.
pub fn insert_after(doc: &mut Doc, i: usize, text: &str) -> usize {
    let kind = doc.paras[i].kind;
    let mut p = plain(kind, text);
    if kind.is_heading() {
        p.id = Some(new_heading_id());
    }
    if kind == Kind::Normal {
        // A cite here is a paragraph holding cite text; without the mark the
        // line would be card text and its token could never be used again.
        p.runs.iter_mut().for_each(|r| r.marks.evidence = Some(Evidence::Cite));
    }
    p.zone = doc.paras[i].zone;
    let at = match kind {
        Kind::Tag | Kind::Analytic => heading_range(doc, i).map_or(i + 1, |r| r.end),
        _ => i + 1,
    };
    doc.paras.insert(at, p);
    at
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::plugin_extract::parse_token;

    fn doc() -> Doc {
        let mut d = Doc::new(vec![Para::text_para(Kind::Block, "B"), Para::text_para(Kind::Tag, "Tag one"), Para::text_para(Kind::Normal, "abcd"), Para::text_para(Kind::Tag, "Tag two"), Para::text_para(Kind::Normal, "more")]);
        for (i, id) in [(0, "b"), (1, "t1"), (3, "t2")] {
            d.paras[i].id = Some(id.into());
        }
        d
    }

    fn shape(d: &Doc) -> Vec<(Kind, String)> {
        d.paras.iter().map(|p| (p.kind, p.text())).collect()
    }

    fn at(p: usize, o: usize) -> Selection {
        Selection::caret(Pos::new(p, o))
    }

    fn body(s: &str) -> (Kind, String) {
        (Kind::Normal, s.into())
    }

    #[test]
    fn bodies_go_in_at_the_caret() {
        // Mid-line: the old line splits and its end joins the last new one.
        let mut d = doc();
        let r = insert(&mut d, at(2, 2), "x\r\ny", "card", true, &[], false);
        assert_eq!(shape(&d)[2..5], [body("ab"), body("x"), body("ycd")]);
        assert_eq!(r.sel, at(4, 1), "after the inserted text, before the old line's end");
        // At the start and in an empty line nothing blank is left behind.
        let mut d = doc();
        insert(&mut d, at(2, 0), "x\ny", "body", true, &[], false);
        assert_eq!(shape(&d)[2..4], [body("x"), body("yabcd")]);
        let mut d = Doc::new(vec![Para::text_para(Kind::Normal, "")]);
        insert(&mut d, at(0, 0), "x\ny", "body", true, &[], false);
        assert_eq!(shape(&d), [body("x"), body("y")]);
        // In a tag the text is card text, never a second tag.
        let mut d = doc();
        insert(&mut d, at(1, 7), "x", "card", true, &[], false);
        assert_eq!(shape(&d)[1..3], [(Kind::Tag, "Tag one".into()), body("x")]);
        // Inline goes into the line, over the selection.
        let mut d = doc();
        insert(&mut d, Selection { anchor: Pos::new(2, 1), head: Pos::new(2, 3) }, "ZZ", "inline", false, &[], false);
        assert_eq!(d.paras[2].text(), "aZZd");
    }

    /// What the Electron app's `buildExternalInsertTransaction` gives for each
    /// caret, text and role, on one small document.
    #[test]
    fn places_text_where_the_electron_app_does() {
        let k = |c: &str| match c {
            "p" => Kind::Pocket,
            "b" => Kind::Block,
            "t" => Kind::Tag,
            "u" => Kind::Undertag,
            _ => Kind::Normal,
        };
        let build = |s: &str| Doc::new(s.split('|').map(|p| p.split_once(':').unwrap()).map(|(c, t)| Para::text_para(k(c), t)).collect());
        let show = |d: &Doc| {
            let c = |x| ["p", "b", "t", "u", "n"].into_iter().find(|c| k(c) == x).unwrap();
            d.paras.iter().map(|p| format!("{}:{}", c(p.kind), p.text())).collect::<Vec<_>>().join("|")
        };
        const A: &str = "p:1AC|b:|t:Tag|u:und|n:abcd|n:loose";
        const E: &str = "p:1AC|b:|t:|u:|n:abcd|n:loose";
        let cases = [
            (A, (0, 0), "X\nY", "body", "p:|n:X|n:Y1AC|b:|t:Tag|u:und|n:abcd|n:loose", (2, 1)),
            (A, (0, 1), "X\nY", "body", "p:1|n:X|n:YAC|b:|t:Tag|u:und|n:abcd|n:loose", (2, 1)),
            (A, (0, 3), "X\nY", "body", "p:1AC|n:X|n:Y|b:|t:Tag|u:und|n:abcd|n:loose", (2, 1)),
            (A, (1, 0), "X\nY", "body", "p:1AC|n:X|n:Y|t:Tag|u:und|n:abcd|n:loose", (2, 1)),
            (A, (2, 0), "X\nY", "body", "p:1AC|b:|t:|n:X|n:YTag|u:und|n:abcd|n:loose", (4, 1)),
            (A, (2, 3), "X\nY", "body", "p:1AC|b:|t:Tag|n:X|n:Y|u:und|n:abcd|n:loose", (4, 1)),
            (A, (3, 0), "X\nY", "body", "p:1AC|b:|t:Tag|n:X|n:Yund|n:abcd|n:loose", (4, 1)),
            (A, (4, 0), "X\nY", "body", "p:1AC|b:|t:Tag|u:und|n:X|n:Yabcd|n:loose", (5, 1)),
            (A, (4, 2), "X\nY", "body", "p:1AC|b:|t:Tag|u:und|n:ab|n:X|n:Ycd|n:loose", (6, 1)),
            (A, (4, 4), "X\nY", "body", "p:1AC|b:|t:Tag|u:und|n:abcd|n:X|n:Y|n:loose", (6, 1)),
            (A, (5, 0), "X\nY", "body", "p:1AC|b:|t:Tag|u:und|n:abcd|n:X|n:Yloose", (6, 1)),
            (E, (2, 0), "X\nY", "body", "p:1AC|b:|t:|n:X|n:Y|u:|n:abcd|n:loose", (4, 1)),
            (E, (3, 0), "X\nY", "body", "p:1AC|b:|t:|n:X|n:Y|n:abcd|n:loose", (4, 1)),
            // Ours on purpose: the Electron app leaves a bare line break
            // inside the paragraph, which a paragraph here can't hold.
            (A, (4, 2), "P\nQ", "inline", "p:1AC|b:|t:Tag|u:und|n:abP|n:Qcd|n:loose", (5, 1)),
            (A, (4, 2), "P", "tag", "p:1AC|b:|t:Tag|u:und|n:abcd|n:loose|t:P", (4, 2)),
            (A, (0, 3), "P", "block", "p:1AC|b:P|b:|t:Tag|u:und|n:abcd|n:loose", (0, 3)),
            (A, (0, 1), "P", "tag", "t:P|p:1AC|b:|t:Tag|u:und|n:abcd|n:loose", (1, 1)),
        ];
        let mut wrong = Vec::new();
        for (doc, (p, o), text, role, want, (wp, wo)) in cases {
            let mut d = build(doc);
            let r = insert(&mut d, at(p, o), text, role, role != "inline", &[], false);
            let got = (show(&d), r.sel);
            if got != (want.to_string(), at(wp, wo)) {
                wrong.push(format!("{p},{o} {text:?} {role}:\n  got  {got:?}\n  want {want} {wp},{wo}"));
            }
        }
        assert!(wrong.is_empty(), "\n{}", wrong.join("\n"));
    }

    #[test]
    fn headings_take_an_outline_slot_and_leave_the_caret() {
        let mut d = doc();
        let r = insert(&mut d, at(2, 3), "New\nOther", "tag", true, &[], false);
        assert_eq!(shape(&d)[1..6], [(Kind::Tag, "Tag one".into()), body("abcd"), (Kind::Tag, "New".into()), (Kind::Tag, "Other".into()), (Kind::Tag, "Tag two".into())]);
        assert_eq!((r.headings, r.sel), (vec![3, 4], at(2, 3)));
        assert!(d.paras[3].id.is_some() && d.paras[3].id != d.paras[4].id);
        // Above the caret: it moves down with its text.
        let mut d = doc();
        let r = insert(&mut d, at(1, 1), "New", "tag", true, &[], false);
        assert_eq!((r.headings, r.sel), (vec![1], at(2, 1)));
    }

    #[test]
    fn cite_tokens_mark_the_name_and_date() {
        let mut d = Doc::new(vec![Para::text_para(Kind::Normal, "")]);
        insert(&mut d, at(0, 0), "O\u{2019}Neil 24 (Jane, prof)\nSmith wrote", "cite", true, &["o'neil 24,".into(), "Nobody".into()], false);
        let cite: String = d.paras[0].runs.iter().filter(|r| r.marks.evidence == Some(Evidence::Cite)).map(|r| r.text.as_str()).collect();
        assert_eq!(cite, "O\u{2019}Neil 24");
        assert!(!d.paras[1].has_cite());
    }

    #[test]
    fn html_goes_in_as_cards_or_as_a_phrase() {
        let mut d = doc();
        let card = r#"<div class="pmd-card"><h4 class="pmd-tag">From html</h4><p class="pmd-card-body">text</p></div><script>bad()</script>"#;
        insert_html(&mut d, at(2, 3), card, true, false).unwrap();
        assert_eq!(shape(&d)[3..5], [(Kind::Tag, "From html".into()), body("text")]);
        assert!(!d.plain_text().contains("bad"));
        let mut d = doc();
        insert_html(&mut d, at(2, 2), "<b>Q</b>", false, false).unwrap();
        assert_eq!(d.paras[2].text(), "abQcd");
        let mut d = doc();
        insert_html(&mut d, at(2, 2), "<b>Q</b>", true, false).unwrap();
        assert_eq!(shape(&d)[2..4], [body("ab"), body("Qcd")]);
        assert!(insert_html(&mut d, at(0, 0), "<script>x</script>", true, false).is_none());
    }

    #[test]
    fn replacing_a_line_keeps_its_formatting() {
        let m = |e| Marks { evidence: Some(e), ..Default::default() };
        let mut d = Doc::new(vec![Para::new(Kind::Normal, vec![Run::new("Smith 24", m(Evidence::Cite)), Run::plain(" professor of law")])]);
        assert_eq!(replace_line(&mut d, 0, "Smith 24 professor of tax law"), (22, 0, 4));
        assert_eq!(d.paras[0].runs[0].text, "Smith 24");
        assert!(d.paras[0].runs[1..].iter().all(|r| r.marks.evidence.is_none()));
        replace_line(&mut d, 0, "Smyth 25 professor of tax law");
        assert_eq!(d.paras[0].runs[0].text, "Smyth 25", "in the cite's own style");
        assert_eq!(replace_line(&mut d, 0, "Smyth 25 professor of tax law"), (22 + 7, 0, 0));
        // "aa" to "aaa" shares two characters, not four.
        let mut d = Doc::new(vec![Para::text_para(Kind::Tag, "aa")]);
        replace_line(&mut d, 0, "aaa");
        assert_eq!(d.paras[0].text(), "aaa");
        replace_line(&mut d, 0, "b");
        assert_eq!(d.paras[0].text(), "b");
    }

    #[test]
    fn write_back_by_token() {
        let mut d = doc();
        let tok = |d: &Doc, i| parse_token(&token_for(d, i, "doc", "T", None)).unwrap();
        // A second tag goes after the first one's card, and has its own token.
        let i = target(&d, &tok(&d, 1)).unwrap();
        let n = insert_after(&mut d, i, "Next");
        assert_eq!((n, d.paras[n].kind), (3, Kind::Tag));
        assert_eq!(target(&d, &tok(&d, n)), Ok(3));
        // Card text can't be written to, and a card that is gone isn't guessed at.
        assert_eq!(target(&d, &tok(&d, 2)), Err("body-text"));
        let gone = Source { doc_id: "doc".into(), doc_title: "T".into(), heading_id: None, scope_id: Some("t1".into()), anchor: Some(build_anchor(&flatten(&Doc::new(vec![Para::text_para(Kind::Undertag, "not in there at all")])), Pos::new(0, 0), Pos::new(0, 19))) };
        assert_eq!(target(&d, &gone), Err("not-found"), "a jump falls back to the card, a write must not");
        // Beside a cite, the new line is a cite line too.
        d.paras.insert(2, Para::new(Kind::Normal, vec![Run::new("Lee 23", Marks { evidence: Some(Evidence::Cite), ..Default::default() })]));
        let n = insert_after(&mut d, 2, "Kim 22");
        assert!(target(&d, &tok(&d, n)) == Ok(3));
    }
}
