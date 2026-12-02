//! Differential check of the clipboard HTML (`clipboard_html.rs`) against
//! the desktop's copy path: prints a document as ProseMirror JSON and, for
//! each copy case, the selection and the HTML the Rust edition writes. A
//! tsx script serializes the same selections through a desktop editor view
//! and compares.
use cardmirror_core::clipboard_html::{clipboard_html, selection_html, Appearance};
use cardmirror_core::*;
use serde_json::json;

fn main() {
    let m = |f: &dyn Fn(&mut Marks)| {
        let mut k = Marks::default();
        f(&mut k);
        k
    };
    let r = |t: &str, k: Marks| Run::new(t, k);
    let mut tag = Para::text_para(Kind::Tag, "Warming causes extinction & <collapse>");
    tag.num_role = NumRole::Number;
    let mut tag2 = Para::new(Kind::Tag, vec![r("Tag with ", Marks::default()), r("unbolded", m(&|k| k.bold_off = true)), r(" word", Marks::default())]);
    tag2.indent = 720;
    let paras = vec![
        Para::text_para(Kind::Pocket, "1AC"),
        Para::text_para(Kind::Hat, "Advantage One"),
        {
            let mut b = Para::text_para(Kind::Block, "Warming block");
            b.num_restart = false;
            b
        },
        tag,
        Para::new(Kind::Normal, vec![r("Smith ", m(&|k| k.evidence = Some(Evidence::Cite))), r("24", m(&|k| { k.evidence = Some(Evidence::Cite); k.size = Some(26) })), r(" (professor of things)", Marks::default())]),
        Para::new(
            Kind::Normal,
            vec![
                r("Plain lead-in ", Marks::default()),
                r("underlined", m(&|k| k.evidence = Some(Evidence::Underline))),
                r(" and highlighted", m(&|k| { k.evidence = Some(Evidence::Underline); k.highlight = Some("cyan".into()) })),
                r(" emphasis", m(&|k| { k.evidence = Some(Evidence::Emphasis); k.highlight = Some("cyan".into()) })),
                r(" small", m(&|k| k.size = Some(16))),
                r(" shaded", m(&|k| k.shading = Some("D2D2D2".into()))),
                r(" dark", m(&|k| k.highlight = Some("darkBlue".into()))),
                r(" red text", m(&|k| k.color = Some("C00000".into()))),
                r(" auto", m(&|k| k.color = Some("000000".into()))),
                r(" bold", m(&|k| k.bold = true)),
                r(" ital", m(&|k| k.italic = true)),
                r(" strike", m(&|k| k.strike = true)),
                r("2", m(&|k| k.superscript = true)),
                r("x", m(&|k| k.subscript = true)),
                r(" link", m(&|k| k.link = Some("https://example.com/?a=1&b=\"2\"".into()))),
                r(" font", m(&|k| k.font = Some("Arial".into()))),
                r(" ul-direct", m(&|k| k.underline_direct = true)),
                r("¶", m(&|k| { k.pilcrow = true; k.size = Some(12) })),
                r(" commented", m(&|k| k.comments = vec!["t1".into()])),
                r(" mixed", m(&|k| { k.evidence = Some(Evidence::Underline); k.size = Some(20); k.highlight = Some("yellow".into()); k.bold = true })),
                r("\u{a0}end", Marks::default()),
            ],
        ),
        Para::new(Kind::Undertag, vec![r("An undertag ", Marks::default()), r("marked", m(&|k| k.undertag = true))]),
        tag2,
        Para::text_para(Kind::Normal, "Second card body"),
        Para::new(Kind::Analytic, vec![r("An analytic ", Marks::default()), r("with mark", m(&|k| k.analytic = true))]),
        Para::text_para(Kind::Normal, "Analytic body"),
        {
            let mut p = Para::text_para(Kind::Normal, "Loose centred paragraph");
            p.align = Some("center".into());
            p.indent = 360;
            p
        },
        Para::text_para(Kind::Undertag, "Loose undertag"),
    ];
    let mut doc = Doc::new(paras);
    for (i, p) in doc.paras.iter_mut().enumerate() {
        if p.kind.is_heading() {
            p.id = Some(format!("00000000-0000-4000-8000-{i:012}"));
        }
    }
    let pos = |p: usize, o: usize| Pos::new(p, o);
    let len = |p: usize| doc.paras[p].len();
    // (from, to, open)
    let cases: Vec<(Pos, Pos, bool)> = vec![
        (pos(5, 3), pos(5, 40), true),   // inside one body paragraph
        (pos(3, 2), pos(3, 9), true),    // inside a tag (context peels to the card)
        (pos(3, 0), pos(5, len(5)), true), // a whole card's text
        (pos(0, 0), pos(12, len(12)), true), // everything
        (pos(4, 2), pos(6, 4), true),    // across paragraphs in one card
        (pos(1, 3), pos(3, 4), true),    // hat into a card
        (pos(9, 0), pos(11, 5), true),   // analytic unit into its last paragraph
        (pos(5, 3), pos(8, 4), true),    // card body into the next card
        (pos(6, 2), pos(12, 4), true),   // undertag into the trailing undertag
        (pos(2, 0), pos(2, 4), true),    // inside a block heading
        (pos(5, 0), pos(5, len(5)), true), // a whole body paragraph's text
        (pos(3, 0), pos(6, len(6)), false), // whole card (a command copy)
        (pos(0, 0), pos(12, len(12)), false),
        (pos(7, 0), pos(8, len(8)), false),
    ];
    let mut alt = Appearance::default();
    alt.cite_underlined = true;
    alt.hat_underline_double = false;
    alt.emphasis_box = false;
    alt.pocket_box = false;
    alt.underline_size = 1.5;
    alt.body_font = "Calibri".into();
    alt.normal = 12.0;
    alt.cite = 14.5;
    let mut out = Vec::new();
    for (k, (a, b, open)) in cases.iter().enumerate() {
        let app = if k % 3 == 2 { alt.clone() } else { Appearance::default() };
        let html = if *open { selection_html(&doc, *a, *b, &app) } else { clipboard_html(&doc.slice(*a, *b), &doc.threads, &app) };
        out.push(json!({
            "from": [a.para, a.offset], "to": [b.para, b.offset], "open": open, "alt": k % 3 == 2, "html": html,
        }));
    }
    let app = |a: &Appearance| {
        json!({
            "sizes": { "normal": a.normal, "pocket": a.pocket, "hat": a.hat, "block": a.block, "tag": a.tag, "analytic": a.analytic,
                       "cite": a.cite, "underline": a.underline, "emphasis": a.emphasis, "undertag": a.undertag },
            "colors": { "analytic": a.analytic_color, "undertag": a.undertag_color, "readingMarker": "#FF0000", "zoneDiverged": "#C0504D" },
            "typography": { "citeUnderlined": a.cite_underlined, "underlineBold": false, "hatUnderlineDouble": a.hat_underline_double,
                            "emphasisBold": true, "emphasisItalic": false, "emphasisBox": a.emphasis_box, "emphasisBoxSize": a.emphasis_box_size,
                            "pocketBox": a.pocket_box, "pocketBoxSize": a.pocket_box_size, "underlineSize": a.underline_size,
                            "undertagItalic": true, "undertagBold": false },
            "bodyFont": a.body_font,
        })
    };
    let v = json!({ "doc": native::doc_json(&doc), "cases": out, "appearance": app(&Appearance::default()), "alt": app(&alt) });
    println!("{}", serde_json::to_string_pretty(&v).unwrap());
}
