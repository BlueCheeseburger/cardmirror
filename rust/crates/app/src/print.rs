//! Print… (`print-doc.ts`): the document as it looks on screen, in light
//! colors, as an HTML page with print rules (a card that fits stays on one
//! page, headings stay with what follows), opened in the default browser,
//! which shows the computer's print dialog. In read mode it prints what read
//! mode shows.

use cardmirror_core::docx_import::highlight_hex;
use cardmirror_core::{Doc, Evidence, Kind, Marks, Para};

use crate::display::Display;

fn esc(s: &str) -> String {
    s.replace('&', "&amp;").replace('<', "&lt;").replace('>', "&gt;").replace('"', "&quot;")
}

fn run_style(kind: Kind, m: &Marks, d: &Display) -> String {
    let mut css = Vec::new();
    let bold = (kind.bold_by_default() || kind == Kind::Analytic || m.bold || matches!(m.evidence, Some(Evidence::Cite) | Some(Evidence::Emphasis))) && !m.bold_off;
    css.push(format!("font-weight:{}", if bold { 700 } else { 400 }));
    if m.italic || m.undertag || kind == Kind::Undertag {
        css.push("font-style:italic".into());
    }
    let mut pt = match m.evidence {
        Some(Evidence::Cite) if kind == Kind::Normal => d.cite_pt,
        _ => d.kind_pt(kind),
    };
    let plain_body = kind == Kind::Normal && m.evidence.is_none() && !m.underline_direct && !m.bold && m.highlight.is_none();
    if plain_body && m.size.is_none() {
        pt *= d.small_body_ratio;
    }
    if let Some(hp) = m.size {
        pt = hp as f32 / 2.0;
    } else if m.pilcrow {
        pt = 6.0;
    }
    css.push(format!("font-size:{pt}pt"));
    let mut deco = Vec::new();
    if matches!(m.evidence, Some(Evidence::Underline) | Some(Evidence::Emphasis)) || m.underline_direct || m.link.is_some() {
        deco.push("underline");
    }
    if m.strike {
        deco.push("line-through");
    }
    if !deco.is_empty() {
        css.push(format!("text-decoration:{}", deco.join(" ")));
    }
    if m.evidence == Some(Evidence::Emphasis) {
        // Verbatim's emphasis: underlined, bold, boxed.
        css.push("outline:1px solid #000;outline-offset:0".into());
    }
    if let Some(c) = &m.color {
        css.push(format!("color:#{c}"));
    }
    if let Some(s) = &m.shading {
        css.push(format!("background:#{s}"));
    }
    if let Some(h) = m.highlight.as_deref().filter(|h| !h.eq_ignore_ascii_case("none")) {
        if let Some(hex) = highlight_hex(h) {
            css.push(format!("background:#{hex}"));
        }
    }
    if m.superscript {
        css.push("vertical-align:super;font-size:65%".into());
    } else if m.subscript {
        css.push("vertical-align:sub;font-size:65%".into());
    }
    css.join(";")
}

fn para_html(p: &Para, number: Option<String>, d: &Display) -> String {
    let mut inner = String::new();
    if let Some(n) = number {
        inner.push_str(&format!("<span class=\"num\">{} </span>", esc(&n)));
    }
    if p.kind == Kind::Raw {
        let Some(g) = p.grid.as_deref() else { return String::new() };
        let mut rows = vec![String::new(); g.rows()];
        for (r, c, cell) in g.each() {
            let (cs, rs) = g.spans[r][c];
            let tag = if cell.header { "th" } else { "td" };
            let paras: String = cell.paras.iter().map(|p| para_html(p, None, d)).collect();
            rows[r].push_str(&format!("<{tag} colspan=\"{cs}\" rowspan=\"{rs}\">{paras}</{tag}>"));
        }
        let known = !g.widths.is_empty() && g.widths.iter().all(|w| *w > 0);
        let widths: String = if known { g.widths.iter().map(|w| format!("<col style=\"width:{w}px\">")).collect() } else { String::new() };
        let style = if known { format!(" style=\"table-layout:fixed;max-width:100%;width:{}px\"", g.widths.iter().sum::<u32>()) } else { String::new() };
        return format!("<table{style}>{widths}{}</table>", rows.iter().map(|r| format!("<tr>{r}</tr>")).collect::<String>());
    }
    for r in &p.runs {
        if let Some(img) = &r.image {
            use base64::Engine;
            let (w, h) = img.size_px();
            inner.push_str(&format!(
                "<img src=\"data:{};base64,{}\" style=\"width:{w}px;height:{h}px;max-width:100%\" alt=\"{}\">",
                img.content_type,
                base64::engine::general_purpose::STANDARD.encode(&img.data),
                esc(&img.alt)
            ));
            continue;
        }
        if r.note.is_some() {
            inner.push_str("<sup>*</sup>");
            continue;
        }
        let text = esc(&r.text).replace('\u{2028}', "<br>");
        match &r.marks.link {
            Some(l) => inner.push_str(&format!("<a href=\"{}\" style=\"{}\">{text}</a>", esc(l), run_style(p.kind, &r.marks, d))),
            None => inner.push_str(&format!("<span style=\"{}\">{text}</span>", run_style(p.kind, &r.marks, d))),
        }
    }
    if inner.is_empty() {
        inner.push_str("&nbsp;");
    }
    let class = match p.kind {
        Kind::Pocket => "pocket",
        Kind::Hat => "hat",
        Kind::Block => "block",
        Kind::Tag => "tag",
        Kind::Analytic => "analytic",
        Kind::Undertag => "undertag",
        _ => "body",
    };
    let indent = if p.indent > 0 { format!(" style=\"margin-left:{}in\"", p.indent as f32 / 1440.0) } else { String::new() };
    format!("<p class=\"{class}\"{indent}>{inner}</p>")
}

/// The print page, or None when there's nothing to print.
pub fn print_html(doc: &Doc, d: &Display, title: &str) -> Option<String> {
    if doc.paras.iter().all(|p| p.text().trim().is_empty() && p.kind != Kind::Raw && !p.runs.iter().any(|r| r.image.is_some())) {
        return None;
    }
    let numbers = if d.show_numbering { doc.numbering() } else { vec![None; doc.paras.len()] };
    let mut body = String::new();
    let mut i = 0;
    while i < doc.paras.len() {
        let p = &doc.paras[i];
        if matches!(p.kind, Kind::Tag | Kind::Analytic) {
            // A card that fits on a page isn't split across two.
            let r = doc.card_range(i);
            body.push_str("<div class=\"card\">");
            for k in r.clone() {
                body.push_str(&para_html(&doc.paras[k], numbers[k].as_ref().map(|l| d.number_text(l)), d));
            }
            body.push_str("</div>");
            i = r.end;
        } else {
            body.push_str(&para_html(p, None, d));
            i += 1;
        }
    }
    let font = d.font.clone().unwrap_or_else(|| "Calibri".into());
    Some(format!(
        r#"<!doctype html><html><head><meta charset="utf-8"><title>{title}</title><style>
* {{ -webkit-print-color-adjust: exact; print-color-adjust: exact; }}
body {{ font-family: "{font}", Calibri, Carlito, sans-serif; color: #000; background: #fff; margin: 0.6in; font-size: {body}pt; }}
p {{ margin: 0 0 0.25em; line-height: 1.25; }}
.pocket {{ text-align: center; border: 2px solid #000; padding: 4px; margin: 0.6em 0 0.3em; }}
.hat {{ text-align: center; border-bottom: 3px double #000; margin: 0.6em 0 0.3em; }}
.block, .tag, .analytic {{ margin-top: 0.6em; }}
.pocket, .hat, .block, .tag, .analytic {{ break-after: avoid; page-break-after: avoid; }}
.card {{ break-inside: avoid; page-break-inside: avoid; }}
.num {{ color: #1F4E9C; font-weight: 700; }}
table {{ border-collapse: collapse; margin: 0.4em 0; }} td, th {{ border: 1px solid #999; padding: 2px 6px; vertical-align: top; }} th {{ background: #f0f0f0; }} td p, th p {{ margin: 0; }}
@media print {{ body {{ margin: 0; }} }}
</style></head><body>{body_html}<script>window.addEventListener('load', () => setTimeout(() => window.print(), 200));</script></body></html>"#,
        title = esc(title),
        body = d.body_pt,
        body_html = body
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use cardmirror_core::Run;

    #[test]
    fn cards_stay_together_and_marks_print() {
        let hl = Marks { highlight: Some("cyan".into()), evidence: Some(Evidence::Underline), ..Default::default() };
        let mut d = Doc::new(vec![Para::text_para(Kind::Block, "B"), Para::text_para(Kind::Tag, "T"), Para::new(Kind::Normal, vec![Run::new("read <this>", hl)])]);
        d.paras[1].num_role = cardmirror_core::NumRole::Number;
        let h = print_html(&d, &Display::default(), "x").unwrap();
        assert!(h.contains("<div class=\"card\"><p class=\"tag\"><span class=\"num\">1. </span>"));
        assert!(h.contains("background:#00FFFF") && h.contains("text-decoration:underline") && h.contains("read &lt;this&gt;"));
        assert!(print_html(&Doc::new(vec![Para::text_para(Kind::Normal, " ")]), &Display::default(), "x").is_none());
    }
}
