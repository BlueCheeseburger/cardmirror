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
use crate::tablegrid::{Cell, Grid};

/// Which converter a clipboard's HTML gets (`detectPasteDialect`).
#[derive(Debug, PartialEq, Eq)]
pub enum Dialect {
    /// Copied from CardMirror (either edition): the schema's own DOM.
    CardMirror,
    Word,
    /// Anything else: basic formatting only.
    Generic,
}

pub fn detect(html: &str) -> Dialect {
    let lower = html.to_ascii_lowercase();
    if lower.contains("data-pm-slice") || lower.contains("class=\"pmd-") {
        return Dialect::CardMirror;
    }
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
    let dialect = detect(html);
    if dialect == Dialect::CardMirror {
        return convert_cardmirror(html);
    }
    if dialect == Dialect::Word {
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
    /// Inside a `<mark>`.
    marker: bool,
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
        "mark" => out.marker = true,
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
    for c in block.children() {
        walk_runs(c, &RunStyle::default(), dict, &mut runs);
    }
    runs
}

fn walk_runs(node: ego_tree::NodeRef<Node>, rs: &RunStyle, dict: &StyleDict, runs: &mut Vec<(String, RunStyle)>) {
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
                walk_runs(c, &next, dict, runs);
            }
        }
        _ => {}
    }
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
            if generic && rs.marker {
                m.highlight = Some("yellow".into());
            }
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
    /// A table of data. None for one with a single cell in every row, which
    /// pages use for layout: its text is pasted by itself (`unwrapSingleCellTables`).
    fn data_table(table: &ElementRef, dict: &StyleDict) -> Option<Grid> {
        let own = |e: &ElementRef| e.ancestors().filter_map(ElementRef::wrap).find(|a| a.value().name() == "table").is_some_and(|t| t.id() == table.id());
        let find = |e: &ElementRef, names: &[&str]| e.descendants().filter_map(ElementRef::wrap).filter(|c| names.contains(&c.value().name()) && own(c)).map(|c| c.id()).collect::<Vec<_>>();
        let at = |id| ElementRef::wrap(table.tree().get(id)?);
        let rows: Vec<Vec<ElementRef>> = find(table, &["tr"]).into_iter().filter_map(at).map(|r| find(&r, &["td", "th"]).into_iter().filter_map(at).collect()).collect();
        if rows.iter().all(|r| r.len() <= 1) {
            return None;
        }
        let cell = |td: ElementRef| {
            let span = |k: &str| td.value().attr(k).and_then(|v| v.trim().parse::<u16>().ok()).unwrap_or(1).max(1);
            let mut ps: Vec<Para> = Vec::new();
            let blocks = td.descendants().skip(1).filter_map(ElementRef::wrap).any(|c| BLOCK_TAGS.contains(&c.value().name()) || matches!(c.value().name(), "div" | "table" | "ul" | "ol"));
            if blocks {
                td.children().filter_map(ElementRef::wrap).for_each(|c| visit(c, dict, true, &mut ps));
            } else {
                ps.push(Para::new(Kind::Normal, to_runs(collect_runs(&td, dict), Kind::Normal, true)));
            }
            // A cell holds only text, so a table inside one gives its text.
            let mut paras: Vec<Para> = ps.into_iter().flat_map(|p| p.table_grid().map_or_else(|| vec![p.clone()], |g| g.each().flat_map(|(_, _, c)| c.paras.clone()).collect())).collect();
            for p in &mut paras {
                if let Some(r) = p.runs.first_mut() {
                    r.text = r.text.trim_start().to_string();
                }
                if let Some(r) = p.runs.last_mut() {
                    r.text = r.text.trim_end().to_string();
                }
                p.normalize();
            }
            if paras.is_empty() {
                paras.push(Para::new(Kind::Normal, Vec::new()));
            }
            (Cell { header: td.value().name() == "th", ..Cell::of(paras) }, span("colspan"), span("rowspan"))
        };
        Grid::place(rows.into_iter().map(|r| r.into_iter().map(cell).collect()).collect())
    }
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
        if generic && tag == "table" {
            if let Some(g) = data_table(&el, dict) {
                out.push(Para::table(None, None, g));
                return;
            }
        }
        // Loose text and inline elements between the blocks of a container
        // make paragraphs of their own, a run of them to each.
        let blocky = |c: &ElementRef| {
            let block = |n: &str| BLOCK_TAGS.contains(&n) || matches!(n, "div" | "table" | "ul" | "ol" | "section" | "article" | "hr");
            c.descendants().filter_map(ElementRef::wrap).any(|d| block(d.value().name()))
        };
        let mut loose: Vec<(String, RunStyle)> = Vec::new();
        for c in el.children() {
            match ElementRef::wrap(c) {
                Some(c) if blocky(&c) => {
                    flush_inline(&mut loose, generic, out);
                    visit(c, dict, generic, out);
                }
                _ => walk_runs(c, &RunStyle::default(), dict, &mut loose),
            }
        }
        flush_inline(&mut loose, generic, out);
    }
    fn flush_inline(loose: &mut Vec<(String, RunStyle)>, generic: bool, out: &mut Vec<Para>) {
        let runs = std::mem::take(loose);
        if runs.iter().all(|r| r.0.trim().is_empty()) {
            return;
        }
        let mut p = Para::new(Kind::Normal, to_runs(runs, Kind::Normal, generic));
        if let Some(r) = p.runs.first_mut() {
            r.text = r.text.trim_start().to_string();
        }
        if let Some(r) = p.runs.last_mut() {
            r.text = r.text.trim_end().to_string();
        }
        p.normalize();
        out.push(p);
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

// ---------- CardMirror's own clipboard HTML (the schema's parseDOM) ----------

/// Clipboard HTML copied from CardMirror, read the way the desktop's schema
/// parses it (`parseDOM` in `src/schema/nodes.ts` / `marks.ts`): classes and
/// `data-*` attributes back to nodes and marks, so cards, cites, highlights
/// and sizes survive a copy between the two editions. The frozen display
/// styles are ignored, as the schema ignores them. Comment anchors are
/// dropped: their threads live in the source document.
pub fn convert_cardmirror(html: &str) -> Vec<Para> {
    convert_with_threads(html, true).0
}

thread_local! {
    /// Threads lifted off comment spans during one conversion.
    static PASTED_THREADS: std::cell::RefCell<Vec<Thread>> = const { std::cell::RefCell::new(Vec::new()) };
}

/// Clipboard HTML to paragraphs plus the comment threads that came with
/// it (`data-pmd-thread`, `comment-clipboard.ts`). A comment anchor keeps
/// its mark only when its thread came along; the caller adopts the threads
/// into the document (`Doc::adopt_pasted_threads`).
/// `smart` off (`smartPasteConversion`): Word's styles aren't turned into tags
/// and cites; its text still pastes with its basic formatting.
pub fn convert_with_threads(html: &str, smart: bool) -> (Vec<Para>, Vec<Thread>) {
    if detect(html) != Dialect::CardMirror {
        return (if smart { convert(html) } else { convert_generic(html) }, Vec::new());
    }
    PASTED_THREADS.with(|t| t.borrow_mut().clear());
    let paras = convert_cardmirror_inner(html);
    let threads = PASTED_THREADS.with(|t| std::mem::take(&mut *t.borrow_mut()));
    (paras, threads)
}

fn convert_cardmirror_inner(html: &str) -> Vec<Para> {
    convert_schema(html).0
}

/// Any HTML read by the schema's rules, and whether it was bare inline text
/// with no paragraph of its own.
pub fn convert_schema(html: &str) -> (Vec<Para>, bool) {
    let doc = Html::parse_document(html);
    let body_sel = scraper::Selector::parse("body").unwrap();
    let root = doc.select(&body_sel).next().unwrap_or_else(|| doc.root_element());
    let mut blocks: Vec<serde_json::Value> = Vec::new();
    let mut loose: Vec<serde_json::Value> = Vec::new();
    cm_blocks(root, &mut blocks, &mut loose);
    let inline = blocks.is_empty();
    flush_loose(&mut blocks, &mut loose);
    (crate::native::paras_from_slice_json(&serde_json::json!({ "content": blocks })), inline)
}

fn flush_loose(blocks: &mut Vec<serde_json::Value>, loose: &mut Vec<serde_json::Value>) {
    if loose.is_empty() {
        return;
    }
    // A slice cut inside one paragraph is bare inline content.
    let all_blank = loose.iter().all(|n| n["text"].as_str().is_some_and(|t| t.trim().is_empty()));
    if !all_blank {
        blocks.push(serde_json::json!({ "type": "paragraph", "content": std::mem::take(loose) }));
    }
    loose.clear();
}

fn has_class(el: &ElementRef, c: &str) -> bool {
    el.value().classes().any(|x| x == c)
}

/// `readIndentFromStyle`: `padding-left: Npx` → dxa.
fn cm_indent(el: &ElementRef) -> u64 {
    let style = el.value().attr("style").unwrap_or("");
    for decl in style.split(';') {
        if let Some((k, v)) = decl.split_once(':') {
            if k.trim() == "padding-left" {
                if let Some(n) = v.trim().strip_suffix("px").and_then(|n| n.parse::<f64>().ok()) {
                    return (n * 15.0).round().max(0.0) as u64;
                }
            }
        }
    }
    0
}

fn cm_style(el: &ElementRef, prop: &str) -> Option<String> {
    el.value().attr("style")?.split(';').find_map(|d| {
        let (k, v) = d.split_once(':')?;
        (k.trim() == prop).then(|| v.trim().to_string())
    })
}

fn cm_textblock(el: &ElementRef) -> Option<(&'static str, serde_json::Value)> {
    use serde_json::json;
    let name = el.value().name();
    let indent = cm_indent(el);
    let heading = |ty: &'static str| {
        let mut a = json!({ "indent": indent });
        if ty == "block" && el.value().attr("data-num-restart") == Some("false") {
            a["numRestart"] = json!(false);
        }
        Some((ty, a))
    };
    match name {
        "h1" if has_class(el, "pmd-pocket") => heading("pocket"),
        "h2" if has_class(el, "pmd-hat") => heading("hat"),
        "h3" if has_class(el, "pmd-block") => heading("block"),
        "h4" if has_class(el, "pmd-tag") => heading("tag"),
        "p" if has_class(el, "pmd-analytic") => heading("analytic"),
        "p" if has_class(el, "pmd-undertag") => Some(("undertag", json!({ "indent": indent }))),
        "p" if has_class(el, "pmd-cite-para") => Some(("cite_paragraph", json!({ "indent": indent }))),
        "p" if has_class(el, "pmd-card-body") => Some(("card_body", json!({ "indent": indent }))),
        "p" | "h1" | "h2" | "h3" | "h4" | "h5" | "h6" | "li" | "blockquote" | "pre" => {
            let align = cm_style(el, "text-align").filter(|a| matches!(a.as_str(), "left" | "center" | "right" | "justify"));
            Some(("paragraph", json!({ "indent": indent, "alignment": align })))
        }
        _ => None,
    }
}

fn cm_blocks(el: ElementRef, blocks: &mut Vec<serde_json::Value>, loose: &mut Vec<serde_json::Value>) {
    use serde_json::json;
    for child in el.children() {
        match child.value() {
            Node::Text(t) => cm_text(t, &[], loose),
            Node::Element(_) => {
                let c = ElementRef::wrap(child).unwrap();
                let name = c.value().name();
                if matches!(name, "style" | "script" | "head" | "meta" | "title" | "template" | "iframe" | "object" | "embed" | "noscript") {
                    continue;
                }
                if let Some((ty, attrs)) = cm_textblock(&c) {
                    flush_loose(blocks, loose);
                    let mut inline = Vec::new();
                    cm_inline(c, &[], &mut inline);
                    blocks.push(json!({ "type": ty, "attrs": attrs, "content": inline }));
                } else if name == "div" && (has_class(&c, "pmd-card") || has_class(&c, "pmd-analytic-unit")) {
                    flush_loose(blocks, loose);
                    let ty = if has_class(&c, "pmd-card") { "card" } else { "analytic_unit" };
                    let role = match c.value().attr("data-num-role") {
                        Some(r @ ("number" | "sub")) => r,
                        _ => "none",
                    };
                    let mut kids = Vec::new();
                    let mut stray = Vec::new();
                    cm_blocks(c, &mut kids, &mut stray);
                    flush_loose(&mut kids, &mut stray);
                    blocks.push(json!({ "type": ty, "attrs": { "numRole": role, "numRestart": c.value().attr("data-num-restart") == Some("true") }, "content": kids }));
                } else if name == "table" {
                    flush_loose(blocks, loose);
                    let mut rows = Vec::new();
                    let tr = scraper::Selector::parse("tr").unwrap();
                    let cell = scraper::Selector::parse("td, th").unwrap();
                    for r in c.select(&tr) {
                        let cells: Vec<_> = r
                            .select(&cell)
                            .map(|td| {
                                let mut ps = Vec::new();
                                let mut stray = Vec::new();
                                cm_blocks(td, &mut ps, &mut stray);
                                flush_loose(&mut ps, &mut stray);
                                for p in &mut ps {
                                    p["type"] = json!("paragraph");
                                }
                                if ps.is_empty() {
                                    ps.push(json!({ "type": "paragraph" }));
                                }
                                let span = |k: &str| td.value().attr(k).and_then(|v| v.trim().parse::<u16>().ok()).unwrap_or(1).max(1);
                                let widths: Option<Vec<u32>> = td.value().attr("data-colwidth").and_then(|w| w.split(',').map(|x| x.trim().parse().ok()).collect());
                                json!({
                                    "type": if td.value().name() == "th" { "table_header" } else { "table_cell" },
                                    "attrs": { "colspan": span("colspan"), "rowspan": span("rowspan"), "colwidth": widths },
                                    "content": ps,
                                })
                            })
                            .collect();
                        rows.push(json!({ "type": "table_row", "content": cells }));
                    }
                    blocks.push(json!({ "type": "table", "content": rows }));
                } else if matches!(name, "div" | "section" | "article" | "ul" | "ol" | "body" | "tbody") {
                    flush_loose(blocks, loose);
                    cm_blocks(c, blocks, loose);
                    flush_loose(blocks, loose);
                } else {
                    cm_inline_el(c, &[], loose);
                }
            }
            _ => {}
        }
    }
}

/// Whitespace collapses as ProseMirror's parser does (no `pre`).
fn cm_text(t: &str, marks: &[serde_json::Value], out: &mut Vec<serde_json::Value>) {
    let mut s = String::with_capacity(t.len());
    let mut space = false;
    for c in t.chars() {
        if matches!(c, ' ' | '\t' | '\n' | '\r') {
            if !space {
                s.push(' ');
            }
            space = true;
        } else {
            s.push(c);
            space = false;
        }
    }
    if s.is_empty() {
        return;
    }
    let mut n = serde_json::json!({ "type": "text", "text": s });
    if !marks.is_empty() {
        n["marks"] = serde_json::Value::Array(marks.to_vec());
    }
    out.push(n);
}

fn cm_inline(el: ElementRef, marks: &[serde_json::Value], out: &mut Vec<serde_json::Value>) {
    for child in el.children() {
        match child.value() {
            Node::Text(t) => cm_text(t, marks, out),
            Node::Element(_) => cm_inline_el(ElementRef::wrap(child).unwrap(), marks, out),
            _ => {}
        }
    }
}

/// One inline element: the mark it stands for (if any), then its children.
fn cm_inline_el(c: ElementRef, marks: &[serde_json::Value], out: &mut Vec<serde_json::Value>) {
    use serde_json::json;
    let v = c.value();
    let name = v.name();
    if matches!(name, "script" | "style" | "template" | "iframe" | "object" | "embed" | "noscript") {
        return;
    }
    if name == "img" {
        if let Some(src) = v.attr("src").and_then(|s| s.strip_prefix("data:")) {
            if let Some((ct, data)) = src.split_once(";base64,") {
                let num = |k: &str| v.attr(k).and_then(|x| x.parse::<f64>().ok()).unwrap_or(0.0);
                let mut n = json!({ "type": "image", "attrs": {
                    "data": data, "contentType": ct, "widthEmu": num("data-width-emu"), "heightEmu": num("data-height-emu"),
                    "alt": v.attr("alt").unwrap_or("") } });
                if !marks.is_empty() {
                    n["marks"] = json!(marks);
                }
                out.push(n);
            }
        }
        return;
    }
    if name == "sup" && has_class(&c, "pmd-footnote-ref") {
        let content: serde_json::Value = v.attr("data-content").and_then(|s| serde_json::from_str(s).ok()).unwrap_or(json!([]));
        let kind = if v.attr("data-kind") == Some("endnote") { "endnote" } else { "footnote" };
        out.push(json!({ "type": "footnote", "attrs": { "kind": kind, "content": content } }));
        return;
    }
    if name == "br" {
        cm_text(" ", marks, out);
        return;
    }
    let mut mark: Option<serde_json::Value> = None;
    match name {
        "strong" | "b" => mark = Some(json!({ "type": "bold" })),
        "em" | "i" => mark = Some(json!({ "type": "italic" })),
        "s" | "strike" | "del" => mark = Some(json!({ "type": "strikethrough" })),
        "sup" => mark = Some(json!({ "type": "superscript" })),
        "sub" => mark = Some(json!({ "type": "subscript" })),
        "u" => mark = Some(json!({ "type": "underline_direct" })),
        "a" => {
            if let Some(h) = v.attr("href").filter(|h| !h.trim_start().to_ascii_lowercase().starts_with("javascript:")) {
                mark = Some(json!({ "type": "link", "attrs": { "href": h } }));
            }
        }
        "span" => {
            if let Some(hp) = v.attr("data-half-points").and_then(|x| x.parse::<u32>().ok()) {
                mark = Some(json!({ "type": "font_size", "attrs": { "halfPoints": hp } }));
            } else if has_class(&c, "pmd-cite") {
                mark = Some(json!({ "type": "cite_mark" }));
            } else if has_class(&c, "pmd-underline") {
                mark = Some(json!({ "type": "underline_mark" }));
            } else if has_class(&c, "pmd-emphasis") {
                mark = Some(json!({ "type": "emphasis_mark" }));
            } else if has_class(&c, "pmd-undertag-mark") {
                mark = Some(json!({ "type": "undertag_mark" }));
            } else if has_class(&c, "pmd-analytic-mark") {
                mark = Some(json!({ "type": "analytic_mark" }));
            } else if has_class(&c, "pmd-pilcrow") {
                mark = Some(json!({ "type": "pilcrow_marker" }));
            } else if v.attr("data-bold-off").is_some() {
                mark = Some(json!({ "type": "bold_off" }));
            } else if let Some(c) = v.attr("data-shading") {
                mark = Some(json!({ "type": "shading", "attrs": { "color": c } }));
            } else if has_class(&c, "pmd-highlight") {
                mark = Some(json!({ "type": "highlight", "attrs": { "color": v.attr("data-highlight").unwrap_or("yellow") } }));
            } else if let Some(col) = v.attr("data-color").filter(|x| x.len() == 6 && x.chars().all(|c| c.is_ascii_hexdigit())) {
                mark = Some(json!({ "type": "font_color", "attrs": { "color": col } }));
            } else if let Some(f) = v.attr("data-font-family") {
                mark = Some(json!({ "type": "font_family", "attrs": { "name": f } }));
            } else if has_class(&c, "pmd-comment-range") {
                let thread = v.attr("data-pmd-thread").and_then(|j| serde_json::from_str::<Thread>(j).ok());
                if let (Some(t), Some(id)) = (thread, v.attr("data-comment-id")) {
                    if t.id == id {
                        PASTED_THREADS.with(|p| {
                            let mut p = p.borrow_mut();
                            if !p.iter().any(|x| x.id == t.id) {
                                p.push(t);
                            }
                        });
                        mark = Some(json!({ "type": "comment_range", "attrs": { "threadId": id } }));
                    }
                }
            }
        }
        _ => {}
    }
    match mark {
        Some(m) => {
            let mut ms = marks.to_vec();
            if !ms.iter().any(|x| x["type"] == m["type"]) {
                ms.push(m);
            }
            cm_inline(c, &ms, out);
        }
        None => cm_inline(c, marks, out),
    }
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
    fn web_text_between_blocks_stays_one_line_and_marks_are_highlights() {
        let ps = convert("one <b>two</b> <mark>three</mark><p>four</p>five");
        assert_eq!(ps.iter().map(|p| p.text()).collect::<Vec<_>>(), ["one two three", "four", "five"]);
        assert_eq!(ps[0].runs.last().unwrap().marks.highlight.as_deref(), Some("yellow"));
    }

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

    #[test]
    fn a_table_from_a_spreadsheet_or_word_stays_a_table() {
        // As Excel writes one.
        let html = r#"<html xmlns:x="urn:schemas-microsoft-com:office:excel"><body><table border=0><col width=64 span=3>
<!--StartFragment--><tr height=20><td height=20>Year</td><td><b>GDP</b> up</td><td></td></tr>
<tr><td rowspan=2>2024</td><td colspan=2 align=right>3.1</td></tr><tr><td>a</td><td><p>b</p><p>c</p></td></tr><!--EndFragment--></table></body></html>"#;
        let p = convert(html);
        assert_eq!(p.len(), 1);
        let g = p[0].table_grid().unwrap();
        assert_eq!(g.text, [["Year", "GDP up", ""], ["2024", "3.1", ""], ["", "a", "b\nc"]]);
        assert_eq!((g.spans[1][0], g.spans[1][1]), ((1, 2), (2, 1)));
        assert!(g.cell(0, 1).paras[0].runs[0].marks.bold);
        // One cell in every row is a page's layout, not data.
        let p = convert("<table><tr><td><p>one</p></td></tr><tr><td><p>two</p></td></tr></table>");
        assert_eq!(p.iter().map(|p| p.text()).collect::<Vec<_>>(), ["one", "two"]);
        // Layout around a table of data, and one inside a cell.
        let p = convert("<table><tr><td><p>x</p><table><tr><td>1</td><td>2</td></tr></table></td></tr></table>");
        assert_eq!((p.len(), p[1].table_grid().unwrap().text), (2, vec![vec!["1".to_string(), "2".into()]]));
        let p = convert("<table><tr><td>k</td><td><table><tr><td>1</td><td>2</td></tr></table></td></tr></table>");
        assert_eq!(p[0].table_grid().unwrap().text, [["k", "1\n2"]]);
    }
}
