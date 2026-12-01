//! Pasting from other apps: clipboard HTML → paragraphs
//! (`src/import/html-paste.ts`, routed like `editor/paste-dialect.ts`).
//!
//! Word's clipboard HTML is classified in two layers, as the TS converter
//! does: style NAMES first (class tokens and `mso-style-name`s resolved
//! through the Verbatim vocabulary), then VISUALS (bold 26 / 22 / 16 pt
//! underlined headings, 13 pt bold cite runs). A Word paste with no debate
//! structure, and any other HTML (web pages, Google Docs), keeps only basic
//! inline formatting in plain paragraphs, like ProseMirror's default paste.

use std::collections::HashMap;

use scraper::{ElementRef, Html, Node};

use crate::model::*;

/// Which converter a clipboard's HTML gets (`detectPasteDialect`).
#[derive(Debug, PartialEq, Eq)]
pub enum Dialect {
    Word,
    /// Anything else: basic formatting only.
    Generic,
}

pub fn detect(html: &str) -> Dialect {
    let lower = html.to_ascii_lowercase();
    if lower.contains("docs-internal-guid-") {
        return Dialect::Generic;
    }
    let word = (lower.contains("<meta") && (lower.contains("content=\"microsoft word") || lower.contains("content=microsoft word") || lower.contains("content=\"word.document") || lower.contains("content=word.document")))
        || lower.contains("xmlns:w=\"urn:schemas-microsoft-com:office:word\"")
        || lower.contains("xmlns:w='urn:schemas-microsoft-com:office:word'");
    if word { Dialect::Word } else { Dialect::Generic }
}

/// Convert clipboard HTML to paragraphs: the Word converter when it finds
/// debate structure, else plain paragraphs with basic formatting.
pub fn convert(html: &str) -> Vec<Para> {
    if detect(html) == Dialect::Word {
        if let Some(p) = convert_word_html(html) {
            return p;
        }
    }
    convert_generic(html)
}

fn tighten(s: &str) -> String {
    s.chars().filter(|c| !c.is_whitespace()).flat_map(|c| c.to_lowercase()).collect()
}

fn para_token(t: &str) -> Option<Kind> {
    Some(match t {
        "heading1" | "pocket" => Kind::Pocket,
        "heading2" | "hat" => Kind::Hat,
        "heading3" | "block" => Kind::Block,
        "heading4" | "tag" => Kind::Tag,
        "analytic" | "analyticreal" => Kind::Analytic,
        "undertag" => Kind::Undertag,
        _ => return None,
    })
}

#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum CharMark {
    Cite,
    Underline,
    Emphasis,
    Undertag,
    Analytic,
}

fn char_token(t: &str) -> Option<CharMark> {
    let m = match t {
        "styleunderline" | "underline" | "styleboldunderline" => CharMark::Underline,
        "style13ptbold" | "cite" | "stylestylebold12pt" | "stylestylebold+12pt" => CharMark::Cite,
        "emphasis" | "textbold" => CharMark::Emphasis,
        "undertagchar" => CharMark::Undertag,
        "analyticchar" => CharMark::Analytic,
        _ => {
            // Word's style-duplication renames ("Emphasis1", "Emphasis Char").
            if t.contains("emphasis") && t != "subtleemphasis" && t != "intenseemphasis" {
                CharMark::Emphasis
            } else {
                return None;
            }
        }
    };
    Some(m)
}

fn canon_pt(k: Kind) -> Option<f32> {
    Some(match k {
        Kind::Pocket => 26.0,
        Kind::Hat => 22.0,
        Kind::Block => 16.0,
        Kind::Tag | Kind::Analytic => 13.0,
        Kind::Undertag => 12.0,
        _ => return None,
    })
}

fn highlight_name(v: &str) -> Option<&'static str> {
    Some(match v {
        "yellow" | "#ffff00" | "#ff0" | "#ffeb70" => "yellow",
        "lime" | "#00ff00" | "#0f0" | "#b8f277" => "green",
        "aqua" | "cyan" | "#00ffff" | "#0ff" | "#03ffff" | "#88c9ff" => "cyan",
        "magenta" | "fuchsia" | "#ff00ff" => "magenta",
        "blue" | "#0000ff" => "blue",
        "red" | "#ff0000" => "red",
        "navy" | "darkblue" => "darkBlue",
        "teal" | "darkcyan" => "darkCyan",
        "green" | "darkgreen" => "darkGreen",
        "maroon" | "darkred" => "darkRed",
        "olive" | "darkyellow" => "darkYellow",
        "gray" | "grey" | "darkgray" => "darkGray",
        "silver" | "lightgray" => "lightGray",
        "black" => "black",
        _ => return None,
    })
}

#[derive(Default, Clone)]
struct ClassInfo {
    mso_name: Option<String>,
    css: String,
}

#[derive(Default)]
struct StyleDict {
    classes: HashMap<String, ClassInfo>,
    elements: HashMap<String, ClassInfo>,
}

fn parse_style_dict(doc: &Html) -> StyleDict {
    let mut d = StyleDict::default();
    let sel = scraper::Selector::parse("style").unwrap();
    for st in doc.select(&sel) {
        let css: String = st.text().collect::<String>().replace("<!--", "").replace("-->", "");
        let mut rest = css.as_str();
        while let Some(open) = rest.find('{') {
            let Some(close) = rest[open..].find('}') else { break };
            let selectors = &rest[..open];
            let body = &rest[open + 1..open + close];
            rest = &rest[open + close + 1..];
            let mso = read_mso_name(body);
            for s in selectors.split(',') {
                let s = s.trim();
                // p.Foo / span.Foo / .Foo
                let cls = s.split_once('.').map(|(tag, c)| (tag, c)).filter(|(tag, c)| {
                    matches!(*tag, "" | "p" | "li" | "div" | "span" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6")
                        && !c.is_empty()
                        && c.chars().all(|ch| ch.is_alphanumeric() || ch == '_' || ch == '-')
                });
                if let Some((_, c)) = cls {
                    record(&mut d.classes, c, mso.clone(), body);
                } else if matches!(s, "b" | "strong" | "i" | "em" | "u" | "span" | "a") {
                    record(&mut d.elements, s, mso.clone(), body);
                }
            }
        }
    }
    d
}

fn record(map: &mut HashMap<String, ClassInfo>, key: &str, mso: Option<String>, body: &str) {
    let e = map.entry(key.to_string()).or_default();
    if mso.is_some() {
        e.mso_name = mso;
    }
    if !e.css.is_empty() {
        e.css.push(';');
    }
    e.css.push_str(body);
}

fn read_mso_name(css: &str) -> Option<String> {
    let i = css.to_ascii_lowercase().find("mso-style-name")?;
    let after = css[i..].split_once(':')?.1.trim_start();
    let raw = if let Some(q) = after.strip_prefix('"') { q.split('"').next()? } else { after.split(';').next()? };
    let v = raw.replace('\\', "").trim().to_string();
    (!v.is_empty()).then_some(v)
}

fn class_tokens(cls: &str, info: Option<&ClassInfo>) -> Vec<String> {
    let mut t = vec![tighten(cls)];
    if let Some(n) = info.and_then(|i| i.mso_name.as_ref()) {
        t.push(tighten(n));
        t.extend(n.split(',').map(tighten));
    }
    t
}

#[derive(Clone, Default, Debug)]
struct RunStyle {
    bold: Option<bool>,
    italic: bool,
    underline: bool,
    strike: bool,
    sup: bool,
    sub: bool,
    char_mark: Option<CharMark>,
    highlight: Option<String>,
    shading: Option<String>,
    color: Option<String>,
    size_pt: Option<f32>,
    href: Option<String>,
    boxed: bool,
}

fn parse_pt(v: &str) -> Option<f32> {
    let i = v.find("pt")?;
    let num: String = v[..i].chars().rev().take_while(|c| c.is_ascii_digit() || *c == '.').collect::<Vec<_>>().into_iter().rev().collect();
    num.parse().ok().filter(|n: &f32| *n > 0.0)
}

fn fold_css(css: &str, out: &mut RunStyle) {
    for decl in css.split(';') {
        let Some((prop, value)) = decl.split_once(':') else { continue };
        let prop = prop.trim().to_ascii_lowercase();
        let v = value.trim().to_ascii_lowercase();
        match prop.as_str() {
            "font-weight" => {
                if matches!(v.as_str(), "bold" | "bolder") || v.len() == 3 && v.starts_with(['5', '6', '7', '8', '9']) {
                    out.bold = Some(true);
                } else if matches!(v.as_str(), "normal" | "400" | "lighter") || v.len() == 3 && v.starts_with(['1', '2', '3']) {
                    out.bold = Some(false);
                }
            }
            "font-style" => {
                if v.contains("italic") || v.contains("oblique") {
                    out.italic = true;
                } else if v == "normal" {
                    out.italic = false;
                }
            }
            "text-decoration" | "text-decoration-line" => {
                if v.contains("underline") {
                    out.underline = true;
                }
                if v.contains("line-through") {
                    out.strike = true;
                }
                if v == "none" {
                    out.underline = false;
                }
            }
            "font-size" => {
                if let Some(pt) = parse_pt(&v) {
                    out.size_pt = Some(pt);
                }
            }
            "mso-highlight" => {
                if let Some(h) = highlight_name(&v) {
                    out.highlight = Some(h.into());
                }
            }
            "background" | "background-color" => {
                if v.is_empty() || matches!(v.as_str(), "transparent" | "none" | "inherit" | "white" | "#ffffff" | "#fff") {
                    continue;
                }
                if let Some(h) = highlight_name(&v) {
                    out.highlight = Some(h.into());
                } else if out.highlight.is_none() {
                    let hex = v.trim_start_matches('#');
                    if v.starts_with('#') && hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                        out.shading = Some(hex.to_uppercase());
                    } else if v.starts_with('#') && hex.len() == 3 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                        out.shading = Some(hex.chars().flat_map(|c| [c, c]).collect::<String>().to_uppercase());
                    }
                }
            }
            "color" => {
                let hex = v.trim_start_matches('#');
                if v.starts_with('#') && hex.len() == 6 && hex.chars().all(|c| c.is_ascii_hexdigit()) {
                    out.color = Some(hex.to_uppercase());
                }
            }
            "vertical-align" => {
                if v.contains("super") {
                    out.sup = true;
                } else if v.contains("sub") {
                    out.sub = true;
                }
            }
            "border" | "mso-border-alt" => {
                if v.contains("solid") {
                    out.boxed = true;
                }
            }
            _ => {}
        }
    }
}

fn fold_element(el: &ElementRef, rs: &RunStyle, dict: &StyleDict) -> RunStyle {
    let mut out = rs.clone();
    let tag = el.value().name().to_ascii_lowercase();
    match tag.as_str() {
        "b" | "strong" => out.bold = Some(true),
        "i" | "em" => out.italic = true,
        "u" => out.underline = true,
        "s" | "strike" | "del" => out.strike = true,
        "sup" => out.sup = true,
        "sub" => out.sub = true,
        "a" => {
            if let Some(h) = el.value().attr("href") {
                out.href = Some(h.to_string());
            }
        }
        _ => {}
    }
    if let Some(r) = dict.elements.get(&tag) {
        fold_css(&r.css, &mut out);
    }
    for cls in el.value().classes() {
        let info = dict.classes.get(cls);
        let mark = class_tokens(cls, info).iter().find_map(|t| char_token(t));
        if let Some(m) = mark {
            out.char_mark = Some(m);
        } else if let Some(i) = info {
            fold_css(&i.css, &mut out);
        }
    }
    if let Some(st) = el.value().attr("style") {
        fold_css(st, &mut out);
    }
    out
}

fn skip(el: &ElementRef) -> bool {
    let name = el.value().name();
    if name.contains(':') || matches!(name, "style" | "script" | "head" | "title" | "meta") {
        return true;
    }
    el.value().attr("style").is_some_and(|s| s.to_ascii_lowercase().replace(' ', "").contains("mso-list:ignore"))
}

fn collect_runs(block: &ElementRef, dict: &StyleDict) -> Vec<(String, RunStyle)> {
    let mut runs = Vec::new();
    fn walk(node: ego_tree::NodeRef<Node>, rs: &RunStyle, dict: &StyleDict, runs: &mut Vec<(String, RunStyle)>) {
        match node.value() {
            Node::Text(t) => {
                let text: String = t.split_whitespace().collect::<Vec<_>>().join(" ");
                // Keep a single space where the source had whitespace at the edges.
                let mut s = String::new();
                if t.starts_with(char::is_whitespace) && !text.is_empty() {
                    s.push(' ');
                }
                s.push_str(&text);
                if t.ends_with(char::is_whitespace) && !text.is_empty() {
                    s.push(' ');
                }
                if text.is_empty() && !t.is_empty() {
                    s.push(' ');
                }
                let s: String = s.chars().filter(|c| !c.is_control() || *c == '\t').collect();
                if !s.is_empty() {
                    runs.push((s, rs.clone()));
                }
            }
            Node::Element(_) => {
                let el = ElementRef::wrap(node).unwrap();
                if skip(&el) {
                    return;
                }
                if el.value().name() == "br" {
                    runs.push((" ".into(), rs.clone()));
                    return;
                }
                let next = fold_element(&el, rs, dict);
                for c in node.children() {
                    walk(c, &next, dict, runs);
                }
            }
            _ => {}
        }
    }
    for c in block.children() {
        walk(c, &RunStyle::default(), dict, &mut runs);
    }
    runs
}

/// A paragraph whose first text is bold 13 pt is a cite line: its bold
/// 13 pt runs become the cite style.
fn cite_visual_rule(runs: &mut [(String, RunStyle)]) {
    let citeish = |rs: &RunStyle| rs.bold == Some(true) && rs.char_mark.is_none() && rs.size_pt.is_some_and(|p| (p - 13.0).abs() < 0.3);
    let Some(first) = runs.iter().find(|r| !r.0.trim().is_empty()) else { return };
    if !citeish(&first.1) {
        return;
    }
    for r in runs.iter_mut() {
        if citeish(&r.1) {
            r.1.char_mark = Some(CharMark::Cite);
            r.1.bold = None;
            r.1.size_pt = None;
        }
    }
}

fn to_runs(runs: Vec<(String, RunStyle)>, kind: Kind, generic: bool) -> Vec<Run> {
    let canon = canon_pt(kind);
    runs.into_iter()
        .map(|(text, rs)| {
            let mut m = Marks::default();
            if !generic {
                match rs.char_mark {
                    Some(CharMark::Cite) => m.evidence = Some(Evidence::Cite),
                    Some(CharMark::Underline) => m.evidence = Some(Evidence::Underline),
                    Some(CharMark::Emphasis) => m.evidence = Some(Evidence::Emphasis),
                    Some(CharMark::Undertag) => m.undertag = true,
                    Some(CharMark::Analytic) => m.analytic = true,
                    None => {
                        if rs.boxed {
                            m.evidence = Some(Evidence::Emphasis);
                        }
                    }
                }
            }
            m.bold = rs.bold == Some(true);
            m.italic = rs.italic;
            if rs.underline && rs.char_mark != Some(CharMark::Underline) {
                m.underline_direct = true;
            }
            m.strike = rs.strike;
            m.superscript = rs.sup;
            m.subscript = rs.sub && !rs.sup;
            m.link = rs.href.filter(|h| crate::docx_import::is_safe_link(h));
            if !generic {
                m.highlight = rs.highlight.clone();
                m.shading = rs.shading;
                if rs.highlight.is_none() {
                    m.color = rs.color.filter(|c| c != "000000");
                }
                if let Some(pt) = rs.size_pt {
                    let normal = (pt - 11.0).abs() < 0.3;
                    let canonical = canon.is_some_and(|c| (pt - c).abs() < 0.3);
                    if !normal && !canonical && rs.char_mark != Some(CharMark::Cite) {
                        m.size = Some((pt * 2.0).round() as u32);
                    }
                }
            }
            Run::new(text, m)
        })
        .collect()
}

fn classify(el: &ElementRef, runs: &[(String, RunStyle)], dict: &StyleDict) -> Kind {
    for cls in el.value().classes() {
        for t in class_tokens(cls, dict.classes.get(cls)) {
            if let Some(k) = para_token(&t) {
                return k;
            }
            if t.contains("analytic") {
                return Kind::Analytic;
            }
        }
    }
    match el.value().name() {
        "h1" => return Kind::Pocket,
        "h2" => return Kind::Hat,
        "h3" => return Kind::Block,
        "h4" => return Kind::Tag,
        _ => {}
    }
    let style = el.value().attr("style").unwrap_or("").to_ascii_lowercase();
    if let Some(i) = style.find("mso-outline-level") {
        let lvl: u32 = style[i..].split_once(':').map(|(_, v)| v.trim().chars().take_while(|c| c.is_ascii_digit()).collect::<String>()).and_then(|s| s.parse().ok()).unwrap_or(0);
        let bold_at = |pt: f32| runs.iter().any(|r| r.1.bold == Some(true) && r.1.size_pt.is_some_and(|p| (p - pt).abs() < 0.3));
        match lvl {
            1 if bold_at(26.0) => return Kind::Pocket,
            2 if bold_at(22.0) => return Kind::Hat,
            3 if runs.iter().any(|r| r.1.bold == Some(true) && r.1.underline && r.1.size_pt == Some(16.0)) => return Kind::Block,
            4 if runs.iter().any(|r| r.1.bold == Some(true) || r.1.char_mark == Some(CharMark::Cite)) => return Kind::Tag,
            _ => {}
        }
    }
    Kind::Normal
}

const BLOCK_TAGS: &[&str] = &["p", "h1", "h2", "h3", "h4", "h5", "h6", "li", "pre", "blockquote"];

fn collect_paras(html: &str, generic: bool) -> Vec<Para> {
    let doc = Html::parse_document(html);
    let dict = if generic { StyleDict::default() } else { parse_style_dict(&doc) };
    let body_sel = scraper::Selector::parse("body").unwrap();
    let root = doc.select(&body_sel).next().unwrap_or_else(|| doc.root_element());
    let mut out = Vec::new();
    fn visit(el: ElementRef, dict: &StyleDict, generic: bool, out: &mut Vec<Para>) {
        if skip(&el) {
            return;
        }
        let tag = el.value().name();
        if BLOCK_TAGS.contains(&tag) {
            let mut runs = collect_runs(&el, dict);
            let meaningful = runs.iter().any(|r| !r.0.replace('\u{a0}', " ").trim().is_empty());
            let kind = if generic { Kind::Normal } else { classify(&el, &runs, dict) };
            if !generic && matches!(kind, Kind::Normal | Kind::Undertag) {
                cite_visual_rule(&mut runs);
            }
            let runs = if meaningful { to_runs(runs, kind, generic) } else { vec![] };
            let mut p = Para::new(kind, runs);
            // Trim the edge spaces whitespace collapsing leaves behind.
            if let Some(r) = p.runs.first_mut() {
                r.text = r.text.trim_start().to_string();
            }
            if let Some(r) = p.runs.last_mut() {
                r.text = r.text.trim_end().to_string();
            }
            p.normalize();
            out.push(p);
            return;
        }
        // Loose inline content directly in a container becomes a paragraph.
        let has_block_child = el.children().filter_map(ElementRef::wrap).any(|c| BLOCK_TAGS.contains(&c.value().name()) || matches!(c.value().name(), "div" | "table" | "ul" | "ol" | "section" | "article"));
        let has_text = el.children().any(|c| matches!(c.value(), Node::Text(t) if !t.trim().is_empty()));
        if !has_block_child && has_text {
            let runs = collect_runs(&el, dict);
            let mut p = Para::new(Kind::Normal, to_runs(runs, Kind::Normal, generic));
            if let Some(r) = p.runs.first_mut() {
                r.text = r.text.trim_start().to_string();
            }
            if let Some(r) = p.runs.last_mut() {
                r.text = r.text.trim_end().to_string();
            }
            p.normalize();
            out.push(p);
            return;
        }
        for c in el.children().filter_map(ElementRef::wrap) {
            visit(c, dict, generic, out);
        }
    }
    visit(root, &dict, generic, &mut out);
    // Drop empty paragraphs at either edge.
    while out.first().is_some_and(|p| p.kind == Kind::Normal && p.text().trim().is_empty()) {
        out.remove(0);
    }
    while out.last().is_some_and(|p| p.kind == Kind::Normal && p.text().trim().is_empty()) {
        out.pop();
    }
    out
}

/// `convertWordHtml`: None when there's no debate structure at all, so the
/// caller falls back to the plain paste.
pub fn convert_word_html(html: &str) -> Option<Vec<Para>> {
    let paras = collect_paras(html, false);
    let structured = paras.iter().any(|p| p.kind != Kind::Normal || p.has_cite());
    (structured && !paras.is_empty()).then_some(paras)
}

/// Default paste of foreign HTML: paragraphs with bold, italic, underline,
/// strike, super/subscript and links.
pub fn convert_generic(html: &str) -> Vec<Para> {
    collect_paras(html, true)
}

#[cfg(test)]
mod tests {
    use super::*;

    const WORD: &str = r#"<html xmlns:o="urn:schemas-microsoft-com:office:office" xmlns:w="urn:schemas-microsoft-com:office:word">
<head><meta name=Generator content="Microsoft Word 15"><style><!--
p.MsoNormal {font-size:11.0pt;}
h4 {mso-style-name:"Heading 4\,Tag";}
span.Style13ptBold {mso-style-name:"Style 13 pt Bold\,Cite"; font-weight:bold;}
span.StyleUnderline {mso-style-name:"Style Underline\,Underline"; text-decoration:underline;}
span.Emphasis1 {mso-style-name:"Emphasis1"; font-weight:bold;}
--></style></head><body>
<h4>Warming causes <b>extinction</b></h4>
<p class=MsoNormal><span class=Style13ptBold>Smith 24</span> (Professor, MIT)</p>
<p class=MsoNormal><span style='font-size:8.0pt'>small words </span><span class=StyleUnderline><span style='background:yellow;mso-highlight:yellow'>read this</span></span><span class=Emphasis1> emph</span></p>
</body></html>"#;

    #[test]
    fn word_paste_keeps_structure() {
        assert_eq!(detect(WORD), Dialect::Word);
        let ps = convert(WORD);
        assert_eq!(ps.iter().map(|p| p.kind).collect::<Vec<_>>(), vec![Kind::Tag, Kind::Normal, Kind::Normal]);
        assert_eq!(ps[0].text(), "Warming causes extinction");
        assert!(ps[1].has_cite());
        let body = &ps[2];
        let read = body.runs.iter().find(|r| r.text == "read this").unwrap();
        assert_eq!(read.marks.evidence, Some(Evidence::Underline));
        assert_eq!(read.marks.highlight.as_deref(), Some("yellow"));
        assert_eq!(body.runs[0].marks.size, Some(16));
        assert!(body.runs.iter().any(|r| r.marks.evidence == Some(Evidence::Emphasis)));
    }

    #[test]
    fn visual_rules_without_names() {
        let html = r#"<meta content="Microsoft Word"><body><p><b><span style="font-size:13pt">Jones 23</span></b> quals</p><p style="mso-outline-level:2"><b><span style="font-size:22pt">A hat</span></b></p></body>"#;
        let ps = convert(html);
        assert!(ps[0].has_cite());
        assert_eq!(ps[1].kind, Kind::Hat);
    }

    #[test]
    fn generic_html_keeps_basic_formatting_only() {
        let html = r#"<html><body><h1>Headline</h1><p>Some <b>bold</b> and <a href="https://x.org">link</a> and <a href="javascript:x">bad</a> <span style="background:yellow">not kept</span></p><div>loose text</div></body></html>"#;
        assert_eq!(detect(html), Dialect::Generic);
        let ps = convert(html);
        assert!(ps.iter().all(|p| p.kind == Kind::Normal));
        assert_eq!(ps.len(), 3);
        assert_eq!(ps[0].text(), "Headline");
        assert!(ps[1].runs.iter().any(|r| r.text == "bold" && r.marks.bold));
        assert!(ps[1].runs.iter().any(|r| r.text == "link" && r.marks.link.as_deref() == Some("https://x.org")));
        assert!(ps[1].runs.iter().all(|r| r.marks.highlight.is_none() && (r.text != "bad" || r.marks.link.is_none())));
        assert_eq!(ps[2].text(), "loose text");
    }

    #[test]
    fn word_without_structure_falls_back() {
        let html = r#"<meta content="Microsoft Word"><body><p class=MsoNormal>Just a sentence.</p></body>"#;
        assert!(convert_word_html(html).is_none());
        assert_eq!(convert(html)[0].text(), "Just a sentence.");
    }
}
