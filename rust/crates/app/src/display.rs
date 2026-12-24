//! Display config: how each paragraph kind and mark looks on screen. This
//! is the per-user "layer 2" of ARCHITECTURE.md §5 and never reaches a
//! file. Direct formatting on runs (size, color, highlight) wins over it.

use cardmirror_core::docx_import::highlight_hex;
use cardmirror_core::edit::is_marker_run;
use cardmirror_core::{Evidence, Kind, Marks, Para};
use eframe::egui::{text::LayoutJob, Align, Color32, FontId, Stroke, TextFormat};
use serde::{Deserialize, Serialize};

use crate::fonts;

/// Footnotes and endnotes counted before the paragraph being laid out. Where
/// the count stands is no part of how a document looks, so two are always equal.
#[derive(Clone, Debug, Default)]
pub struct NotesBefore(pub std::cell::Cell<(u32, u32)>);

impl PartialEq for NotesBefore {
    fn eq(&self, _: &Self) -> bool {
        true
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Display {
    #[serde(skip)]
    pub notes_before: NotesBefore,
    pub zoom: f32,
    /// The theme actually showing (follows `theme`; not a setting of its own).
    pub dark: bool,
    /// "system" (default: follow the operating system, live), "light" or "dark",
    /// as the desktop's Theme setting.
    pub theme: String,
    /// Point sizes per kind.
    pub pocket_pt: f32,
    pub hat_pt: f32,
    pub block_pt: f32,
    pub tag_pt: f32,
    pub analytic_pt: f32,
    pub undertag_pt: f32,
    pub body_pt: f32,
    pub cite_pt: f32,
    /// Size of body text that is not underlined, emphasized or cited, as
    /// a fraction of `body_pt` (Verbatim users "shrink" it). 1.0 = off.
    pub small_body_ratio: f32,
    /// `maxTextWidthPx`: the text column's widest, in px at zoom 1 (0 = as
    /// wide as the window), and `maxTextWidthAlign`: "left", "center", "right".
    pub max_text_px: u32,
    pub text_align: String,
    /// What versions before 1.22.0 kept instead (780 = no cap): only read,
    /// then moved by `Settings::carry_over`.
    #[serde(skip_serializing)]
    pub page_width: f32,
    /// Default highlight color for F11.
    pub highlight: String,
    /// Read mode: which text stays visible (the five desktop settings).
    pub read: cardmirror_core::readmode::ReadOpts,
    /// Preferred display font family.
    pub font: Option<String>,
    /// Card numbering display (`showCardNumbering` and friends).
    pub show_numbering: bool,
    pub num_format: String,
    pub sub_format: String,
    pub sub_caps: bool,
    pub sub_bold: bool,
    /// Numbers take their heading's color (`cardNumberingMatchHeadingColor`).
    pub num_match: bool,
    /// No emphasis boxes in read mode (`hideEmphasisBordersInReadMode`).
    pub hide_read_boxes: bool,
    /// Indent numbered / lettered cards: "off", "tag" (the tag line) or "card" (the whole card).
    pub num_indent: String,
    pub sub_indent: String,
    /// A faint dot grid over background color so it can be told apart
    /// from highlighting (`distinguishShading`, on by default).
    pub distinguish_shading: bool,
    /// Card body after a reading marker drawn red (`markUnreadAfterMarker`,
    /// off by default); written into Send / Read / Marked Docs saved to Word.
    pub mark_unread: bool,
    /// Reading marks drawn as a flag pill, the rest of their card faded
    /// (`markerPill`, on by default). The text itself doesn't change.
    pub marker_pill: bool,
    /// Style typography (`displayTypography`).
    pub typo: Typography,
    /// Line spacing per paragraph type (`lineHeight` and its siblings).
    pub line_heights: LineHeights,
    /// Space before and after each paragraph type, in points (`displayParagraphSpacing`).
    pub spacing: Spacing,
    /// Analytic, undertag, reading-marker and diverged-copy colors (`displayColors`).
    pub colors: StyleColors,
    /// Underlines drawn in the text's own color (`underlineFollowsFontColor`).
    pub underline_follows_color: bool,
    /// Per-style alignment (`styleAlignments`): "default", "center" or "justify".
    pub align: Alignments,
    /// Cites at normal weight (`unboldCites`).
    pub unbold_cites: bool,
    /// The document's own surface (`docTheme`): "light", "dark" or "follow".
    pub doc_theme: String,
    /// Highlights / backgrounds shown in override colors (`overrideHighlightColor` …).
    pub override_highlight: bool,
    pub highlight_slots: Vec<String>,
    pub override_shading: bool,
    pub shading_slots: Vec<String>,
    /// Shape-coded underlines on annotations (`annotationShapes`).
    pub annotation_shapes: bool,
    /// The Okabe-Ito palette for colors that carry meaning (`colorVisionFriendly`).
    pub color_vision: bool,
    /// This document's highlight and background colors, most used first (for
    /// the override slots); set by the editor before laying out.
    #[serde(skip)]
    pub rank: (Vec<String>, Vec<String>),
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Typography {
    pub cite_underlined: bool,
    pub underline_bold: bool,
    pub hat_double: bool,
    pub emphasis_bold: bool,
    pub emphasis_italic: bool,
    pub emphasis_box: bool,
    pub emphasis_box_pt: f32,
    pub pocket_box: bool,
    pub pocket_box_pt: f32,
    /// 0 = the font's own thickness.
    pub underline_pt: f32,
    pub undertag_italic: bool,
    pub undertag_bold: bool,
}

impl Default for Typography {
    fn default() -> Self {
        Typography { cite_underlined: false, underline_bold: false, hat_double: true, emphasis_bold: true, emphasis_italic: false, emphasis_box: true, emphasis_box_pt: 1.0, pocket_box: true, pocket_box_pt: 2.25, underline_pt: 0.0, undertag_italic: true, undertag_bold: false }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct LineHeights {
    pub body: f32,
    pub cite: f32,
    pub tag: f32,
    pub analytic: f32,
    pub heading: f32,
    pub undertag: f32,
}

impl Default for LineHeights {
    fn default() -> Self {
        LineHeights { body: 1.3, cite: 1.2, tag: 1.2, analytic: 1.2, heading: 1.2, undertag: 1.2 }
    }
}

/// Points before / after each paragraph type.
#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Spacing {
    pub body: (f32, f32),
    pub cite: (f32, f32),
    pub tag: (f32, f32),
    pub analytic: (f32, f32),
    pub pocket: (f32, f32),
    pub hat: (f32, f32),
    pub block: (f32, f32),
    pub undertag: (f32, f32),
}

impl Default for Spacing {
    fn default() -> Self {
        Spacing { body: (0.0, 0.0), cite: (0.0, 0.0), tag: (9.0, 3.0), analytic: (9.0, 3.0), pocket: (18.0, 9.0), hat: (15.0, 6.0), block: (12.0, 6.0), undertag: (0.0, 0.0) }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct StyleColors {
    pub analytic: String,
    pub undertag: String,
    pub reading_marker: String,
    pub zone_diverged: String,
}

impl Default for StyleColors {
    fn default() -> Self {
        StyleColors { analytic: "#1F3864".into(), undertag: "#385623".into(), reading_marker: "#FF0000".into(), zone_diverged: "#C0504D".into() }
    }
}

#[derive(Clone, Debug, Serialize, Deserialize, PartialEq)]
#[serde(default)]
pub struct Alignments {
    pub tag: String,
    pub paragraph: String,
    pub card_body: String,
    pub analytic_body: String,
    pub analytic: String,
    pub undertag: String,
    pub cite_paragraph: String,
}

impl Default for Alignments {
    fn default() -> Self {
        let d = || "default".to_string();
        Alignments { tag: d(), paragraph: d(), card_body: d(), analytic_body: d(), analytic: d(), undertag: d(), cite_paragraph: d() }
    }
}

/// Where a paragraph sits, for the per-style alignment.
#[derive(Clone, Copy, Debug, Default, PartialEq)]
pub enum Place {
    #[default]
    Loose,
    InCard,
    InAnalyticUnit,
}

/// The next note's number, counting it: 1, 2, 3 for footnotes, i, ii, iii for
/// endnotes.
pub fn next_note(before: &mut (u32, u32), endnote: bool) -> String {
    let n = if endnote { &mut before.1 } else { &mut before.0 };
    *n += 1;
    if endnote { roman(*n) } else { n.to_string() }
}

fn roman(mut n: u32) -> String {
    const T: &[(u32, &str)] = &[(1000, "m"), (900, "cm"), (500, "d"), (400, "cd"), (100, "c"), (90, "xc"), (50, "l"), (40, "xl"), (10, "x"), (9, "ix"), (5, "v"), (4, "iv"), (1, "i")];
    let mut s = String::new();
    for (v, r) in T {
        while n >= *v {
            s.push_str(r);
            n -= v;
        }
    }
    s
}

impl Default for Display {
    fn default() -> Self {
        Display {
            notes_before: NotesBefore::default(),
            zoom: 1.0,
            dark: false,
            theme: "system".into(),
            pocket_pt: 26.0,
            hat_pt: 22.0,
            block_pt: 16.0,
            tag_pt: 13.0,
            analytic_pt: 13.0,
            undertag_pt: 12.0,
            body_pt: 11.0,
            cite_pt: 13.0,
            small_body_ratio: 1.0,
            max_text_px: 0,
            text_align: "center".into(),
            page_width: 780.0,
            highlight: "yellow".into(),
            read: Default::default(),
            font: None,
            show_numbering: true,
            num_format: "period".into(),
            sub_format: "period".into(),
            sub_caps: false,
            sub_bold: true,
            num_match: false,
            hide_read_boxes: false,
            num_indent: "off".into(),
            sub_indent: "off".into(),
            distinguish_shading: true,
            mark_unread: false,
            marker_pill: true,
            typo: Typography::default(),
            line_heights: LineHeights::default(),
            spacing: Spacing::default(),
            colors: StyleColors::default(),
            underline_follows_color: false,
            align: Alignments::default(),
            unbold_cites: false,
            doc_theme: "light".into(),
            override_highlight: false,
            highlight_slots: vec!["#ffff00".into()],
            override_shading: false,
            shading_slots: vec!["#d2d2d2".into()],
            annotation_shapes: false,
            color_vision: false,
            rank: Default::default(),
        }
    }
}

/// How much of the text after a mark still shows (`.pmd-marker-faded`).
pub const FADE: f32 = 0.36;

/// "2:15" from "Marked at 2:15" or "Marked 2:15".
pub fn pill_time(text: &str) -> &str {
    text.rsplit(' ').next().unwrap_or(text)
}

pub struct Palette {
    pub text: Color32,
    pub page: Color32,
    pub muted: Color32,
    pub link: Color32,
    pub selection: Color32,
    pub find: crate::chrome::FindColors,
    /// Search within selection: its tint and edge.
    pub find_scope: (Color32, Color32),
    pub border: Color32,
    pub raw_bg: Color32,
    pub cursor: Color32,
    pub comment: Color32,
}


/// Lay out a paragraph or cell. epaint keeps the space held before a
/// character (a picture's box, a footnote's number) only on a paragraph's
/// first line, and leaves it out when it centers a line; this puts both right.
pub fn lay_out(mut job: eframe::egui::text::LayoutJob, layout: &dyn Fn(eframe::egui::text::LayoutJob) -> std::sync::Arc<eframe::egui::Galley>) -> std::sync::Arc<eframe::egui::Galley> {
    use eframe::egui::{text::LayoutSection, Galley};
    let boxed = |s: &LayoutSection| s.leading_space > 0.0 && s.format.color == Color32::TRANSPARENT;
    if !job.sections.iter().any(boxed) {
        return layout(job);
    }
    let whole = std::sync::Arc::new(job.clone());
    let mut pieces: Vec<Galley> = Vec::new();
    // Rows that end a piece without a line break of their own.
    let mut seams: Vec<usize> = Vec::new();
    let mut rows = 0;
    loop {
        let mut g = (*layout(job.clone())).clone();
        // The first wrapped line that opens with a box: lay out again from there.
        let (mut at, mut cut, mut leads) = (0, None, Vec::new());
        for (k, r) in g.rows.iter().enumerate() {
            let byte = job.text.char_indices().nth(at).map_or(job.text.len(), |c| c.0);
            let lead = job.sections.iter().find(|s| boxed(s) && s.byte_range.start == byte && !r.glyphs.is_empty()).map(|s| s.leading_space);
            if k > 0 && !g.rows[k - 1].ends_with_newline && lead.is_some() {
                cut = Some((k, byte));
                break;
            }
            leads.push(lead.unwrap_or(0.0));
            at += r.char_count_including_newline();
        }
        g.rows.truncate(leads.len());
        rows += g.rows.len();
        if job.halign == Align::Center {
            for (r, lead) in g.rows.iter_mut().zip(leads) {
                r.pos.x += lead / 2.0;
            }
        }
        pieces.push(g);
        let Some((_, byte)) = cut else { break };
        seams.push(rows - 1);
        job.first_row_min_height = 0.0;
        job.text = job.text[byte..].to_string();
        job.sections.retain(|s| s.byte_range.end > byte);
        for s in &mut job.sections {
            if s.byte_range.start < byte {
                s.leading_space = 0.0;
            }
            s.byte_range = s.byte_range.start.saturating_sub(byte)..s.byte_range.end - byte;
        }
    }
    if pieces.len() == 1 {
        return std::sync::Arc::new(pieces.remove(0));
    }
    let ppp = pieces[0].pixels_per_point;
    let pieces: Vec<_> = pieces.into_iter().map(std::sync::Arc::new).collect();
    let mut g = Galley::concat(whole, &pieces, ppp);
    for k in seams {
        std::sync::Arc::make_mut(&mut g.rows[k].row).ends_with_newline = false;
    }
    std::sync::Arc::new(g)
}

impl Display {
    /// The line-height factor for a paragraph type (`--pmd-line-height*`).
    pub fn line_factor(&self, kind: Kind) -> f32 {
        let l = &self.line_heights;
        match kind {
            Kind::Pocket | Kind::Hat | Kind::Block => l.heading,
            Kind::Tag => l.tag,
            Kind::Analytic => l.analytic,
            Kind::Undertag => l.undertag,
            _ => l.body,
        }
    }

    /// The document shows dark (`docTheme`).
    pub fn doc_dark(&self) -> bool {
        match self.doc_theme.as_str() {
            "dark" => true,
            "follow" => self.dark,
            _ => false,
        }
    }

    /// The document's colors. The page is always white with dark text, in
    /// dark mode too (dark mode darkens the window around it), so a card
    /// looks the way it prints and highlights read as they do in Word.
    pub fn palette(&self) -> Palette {
        let dark = self.doc_dark();
        // Following the app, the page takes its theme colors too.
        let own = (self.doc_theme == "follow").then(|| crate::chrome::current(dark));
        let rgba = |[r, g, b, a]: [u8; 4]| Color32::from_rgba_unmultiplied(r, g, b, a);
        Palette {
            text: if let Some(t) = own { t.text } else if dark { Color32::from_rgb(0xE6, 0xE6, 0xE6) } else { Color32::from_rgb(0x22, 0x22, 0x22) },
            page: if let Some(t) = own { t.bg } else if dark { Color32::from_rgb(0x1A, 0x1A, 0x1A) } else { Color32::WHITE },
            muted: Color32::from_rgb(0x88, 0x88, 0x88),
            link: Color32::from_rgb(0x05, 0x63, 0xC1),
            selection: Color32::from_rgba_unmultiplied(0x33, 0x88, 0xFF, 0x55),
            find: crate::chrome::find_colors(),
            find_scope: if dark { (rgba([107, 143, 238, 31]), rgba([107, 143, 238, 115])) } else { (rgba([40, 103, 216, 15]), rgba([40, 103, 216, 64])) },
            border: if dark { Color32::from_rgb(0xD0, 0xD0, 0xD0) } else { Color32::from_rgb(0x22, 0x22, 0x22) },
            raw_bg: Color32::from_rgb(0xF2, 0xF2, 0xF2),
            cursor: if dark { Color32::WHITE } else { Color32::BLACK },
            comment: if self.color_vision { Color32::from_rgba_unmultiplied(0xF0, 0xE4, 0x42, 0x70) } else { Color32::from_rgba_unmultiplied(0xF5, 0xC5, 0x42, 0x55) },
        }
    }

    pub fn px(&self, pt: f32) -> f32 {
        pt * 4.0 / 3.0 * self.zoom
    }

    /// The color of the highlighter in hand.
    pub fn highlight_swatch(&self) -> Option<Color32> {
        highlight_hex(&self.highlight).and_then(hex)
    }

    pub fn kind_pt(&self, kind: Kind) -> f32 {
        match kind {
            Kind::Pocket => self.pocket_pt,
            Kind::Hat => self.hat_pt,
            Kind::Block => self.block_pt,
            Kind::Tag => self.tag_pt,
            Kind::Analytic => self.analytic_pt,
            Kind::Undertag => self.undertag_pt,
            _ => self.body_pt,
        }
    }

    /// Space above a paragraph, px.
    /// A run's effective size in points, for the formatting-gap size rule
    /// (`effectivePtForNode`): its own size, else the style's.
    pub fn run_pt(&self, kind: Kind, m: &Marks) -> f32 {
        if let Some(hp) = m.size {
            return hp as f32 / 2.0;
        }
        if m.pilcrow {
            return 6.0;
        }
        match m.evidence {
            Some(Evidence::Cite) if kind == Kind::Normal => self.cite_pt,
            _ => self.kind_pt(kind),
        }
    }

    /// Margin above a paragraph, as the desktop's stylesheet (`.pmd-pocket`
    /// 24 px, hat 20, block 16, tag / analytic 12, plain paragraphs 0).
    pub fn space_above(&self, kind: Kind) -> f32 {
        if kind == Kind::Raw {
            return 8.0 * self.zoom;
        }
        self.px(self.spacing_of(kind).0)
    }

    /// Margin below a paragraph. Vertical margins collapse, as in CSS: the
    /// gap is the larger of this and the next paragraph's `space_above`.
    pub fn space_below(&self, kind: Kind) -> f32 {
        if kind == Kind::Raw {
            return 0.0;
        }
        self.px(self.spacing_of(kind).1)
    }

    fn spacing_of(&self, kind: Kind) -> (f32, f32) {
        let s = &self.spacing;
        match kind {
            Kind::Pocket => s.pocket,
            Kind::Hat => s.hat,
            Kind::Block => s.block,
            Kind::Tag => s.tag,
            Kind::Analytic => s.analytic,
            Kind::Undertag => s.undertag,
            _ => s.body,
        }
    }

    /// Lay out one paragraph. `dim` greys out text not read aloud.
    /// "1" + separator → "1."; brackets wrap ("[a]") (`applyNumberingSeparator`).
    pub fn number_text(&self, label: &cardmirror_core::NumLabel) -> String {
        let mut t = label.text();
        if label.sub && self.sub_caps {
            t = t.to_uppercase();
        }
        let sep = if label.sub { &self.sub_format } else { &self.num_format };
        let glyph = match sep.as_str() {
            "paren" => ")",
            "dash" => " -",
            "colon" => ":",
            "emdash" => "\u{2014}",
            "endash" => "\u{2013}",
            "doublehyphen" => "--",
            "triplehyphen" => "---",
            "bracket" | "brackets" => "]",
            _ => ".",
        };
        if sep == "brackets" { format!("[{t}]") } else { format!("{t}{glyph}") }
    }

    /// The text column's widest on screen.
    pub fn text_cap(&self) -> f32 {
        if self.max_text_px == 0 { f32::MAX } else { self.max_text_px as f32 * self.zoom }
    }

    /// Where a capped column sits: 0 at the left edge, 1 at the right.
    pub fn text_side(&self) -> f32 {
        match self.text_align.as_str() {
            "left" => 0.0,
            "right" => 1.0,
            _ => 0.5,
        }
    }

    /// A card number's color: its own, or its heading's.
    pub fn number_color(&self, p: &Para) -> Color32 {
        if !self.num_match {
            return crate::chrome::override_color("pmd-c-card-number").unwrap_or(Color32::from_rgb(0x1F, 0x4E, 0x9C));
        }
        whole_color(p).and_then(hex).unwrap_or_else(|| {
            let plain = cardmirror_core::model::Marks::default();
            self.format(p.kind, &plain, 11.0, false).color
        })
    }

    /// Lay out a paragraph, with a card number drawn first when given.
    pub fn layout_job_numbered(&self, p: &Para, wrap: f32, read_mode: bool, hidden: Option<&[bool]>, faded: &[bool], number: Option<(&str, bool)>, place: Place) -> LayoutJob {
        let mut job = self.layout_job_inner(p, wrap, read_mode, hidden, faded);
        // A paragraph aligned by hand keeps its alignment.
        if p.align.is_none() {
            let a = &self.align;
            let pick = match p.kind {
                Kind::Tag => Some(&a.tag),
                Kind::Analytic => Some(&a.analytic),
                Kind::Undertag => Some(&a.undertag),
                Kind::Normal if p.has_cite() => Some(&a.cite_paragraph),
                Kind::Normal => Some(match place {
                    Place::InCard => &a.card_body,
                    Place::InAnalyticUnit => &a.analytic_body,
                    Place::Loose => &a.paragraph,
                }),
                _ => None,
            };
            match pick.map(String::as_str) {
                Some("center") => job.halign = Align::Center,
                Some("justify") => job.justify = true,
                _ => {}
            }
        }
        if let Some((text, bold)) = number {
            let base = job.sections.first().map(|s| s.format.clone()).unwrap_or_default();
            let f = TextFormat {
                font_id: FontId::new(base.font_id.size, fonts::family(bold, false)),
                color: self.number_color(p),
                background: Color32::TRANSPARENT,
                ..base
            };
            // Prepend "1. " as its own section; the editor maps positions
            // past it (see `Layout::prefix`).
            let prefix = format!("{text} ");
            let n = prefix.len();
            job.text.insert_str(0, &prefix);
            for s in &mut job.sections {
                s.byte_range = (s.byte_range.start + n)..(s.byte_range.end + n);
            }
            job.sections.insert(0, eframe::egui::text::LayoutSection { leading_space: 0.0, byte_range: 0..n, format: f });
        }
        job
    }

    fn layout_job_inner(&self, p: &Para, wrap: f32, read_mode: bool, hidden: Option<&[bool]>, faded: &[bool]) -> LayoutJob {
        let pal = self.palette();
        let mut job = LayoutJob::default();
        job.wrap.max_width = wrap;
        job.halign = match p.kind {
            // Pocket, Hat and Block headings are centered (the desktop's `.pmd-block { text-align: center }`).
            Kind::Pocket | Kind::Hat | Kind::Block => Align::Center,
            _ => match p.align.as_deref() {
                Some("center") => Align::Center,
                Some("right") | Some("end") => Align::RIGHT,
                _ => Align::LEFT,
            },
        };
        if p.kind == Kind::Raw {
            let f = TextFormat {
                font_id: FontId::monospace(self.px(self.body_pt * 0.9)),
                color: pal.muted,
                ..Default::default()
            };
            let label = if p.raw_label.trim().is_empty() { "(table)".to_string() } else { p.raw_label.clone() };
            job.append(&label, 0.0, f);
            return job;
        }
        let base_pt = self.kind_pt(p.kind);
        // A cite paragraph is set at 1.2 (`--pmd-line-height-cite`).
        let cite_para = p.kind == Kind::Normal && p.has_cite();
        let lf = if cite_para { self.line_heights.cite } else { self.line_factor(p.kind) };
        // A line of only shrunk text still sits on the paragraph's own line.
        job.strut = fonts::doc_baseline(self.px(base_pt), self.px(base_pt) * lf);
        if p.runs.is_empty() {
            // An empty paragraph still needs a row of the right height.
            job.append("", 0.0, self.format(p.kind, &Marks::default(), base_pt, read_mode));
            return job;
        }
        // The emphasis box's side borders take up room on the line.
        let mut boxed = false;
        // Read mode lays the kept text out as the desktop's does with
        // `white-space: normal`: a space after a space (or at the start)
        // takes no room, and a plain space separates a kept stretch from
        // the hidden text after it (`pmd-rm-separator`).
        let rm = read_mode && hidden.is_some();
        let (mut last_ws, mut prev_kept) = (true, false);
        let mut notes = self.notes_before.0.get();
        let tiny = || TextFormat { font_id: FontId::new(0.1, fonts::family(false, false)), color: Color32::TRANSPARENT, ..Default::default() };
        for (ri, r) in p.runs.iter().enumerate() {
            let emphasis = r.marks.evidence == Some(Evidence::Emphasis);
            if hidden.is_some_and(|h| h.get(ri).copied().unwrap_or(false)) {
                if let Some(n) = &r.note {
                    next_note(&mut notes, n.endnote);
                }
                // Read mode hides this text. It stays in the galley (one char
                // each, so positions line up) at a size too small to see.
                let n = r.text.chars().count();
                let mut close = if boxed { self.box_line() } else { 0.0 };
                boxed = false;
                let mut rest = n;
                if rm && prev_kept && n > 0 {
                    if !last_ws {
                        let mut f = self.format(p.kind, &Marks::default(), base_pt, read_mode);
                        (f.color, f.background, f.underline, f.strikethrough) = (Color32::TRANSPARENT, Color32::TRANSPARENT, Stroke::NONE, Stroke::NONE);
                        job.append(" ", std::mem::take(&mut close), f);
                        last_ws = true;
                        rest -= 1;
                    }
                }
                if rest > 0 || close > 0.0 {
                    job.append(&" ".repeat(rest), close, tiny());
                }
                prev_kept = false;
                continue;
            }
            let emphasis = emphasis && self.typo.emphasis_box;
            let edge = if emphasis != boxed { self.box_line() } else { 0.0 };
            boxed = emphasis;
            if self.marker_pill && is_marker_run(r) {
                // Room for the pill, then the mark's text too small to see;
                // the editor paints the pill.
                let t: String = r.text.chars().map(|_| ' ').collect();
                let f = TextFormat { font_id: FontId::new(0.1, fonts::family(false, false)), color: Color32::TRANSPARENT, ..Default::default() };
                job.append(&t, self.pill_width(&r.text), f);
                continue;
            }
            if let Some(n) = &r.note {
                // Reserve room for a superscript number; the editor paints it.
                let w = self.note_look(p.kind, &r.marks, &next_note(&mut notes, n.endnote)).1;
                let f = TextFormat {
                    font_id: FontId::new(0.1, fonts::family(false, false)),
                    color: Color32::TRANSPARENT,
                    ..Default::default()
                };
                job.append(&r.text, w, f);
                continue;
            }
            if let Some(img) = &r.image {
                // Reserve the picture's box: leading space for its width and
                // a line height for its height, on an invisible placeholder
                // char. The editor paints the picture into that box.
                let (w, h) = self.image_size(img, wrap);
                let f = TextFormat {
                    font_id: FontId::new(self.px(2.0).max(1.0), fonts::family(false, false)),
                    color: Color32::TRANSPARENT,
                    line_height: Some(h),
                    valign: Align::BOTTOM,
                    ..Default::default()
                };
                // A line may break on either side of this character, as it
                // may around a picture.
                job.append(&r.text.chars().map(|_| '\u{4E00}').collect::<String>(), w, f);
                continue;
            }
            let text: String = r.text.chars().map(|c| if c == '\u{2028}' { '\n' } else { c }).collect();
            let mut f = self.format(p.kind, &r.marks, base_pt, read_mode);
            if faded.get(ri).copied().unwrap_or(false) {
                f.color = f.color.gamma_multiply(FADE);
                f.background = f.background.gamma_multiply(FADE);
                f.underline.color = f.underline.color.gamma_multiply(FADE);
                f.strikethrough.color = f.strikethrough.color.gamma_multiply(FADE);
            }
            if !rm {
                job.append(&text, edge, f);
                continue;
            }
            prev_kept = true;
            // Kept text sets its line at 1.2 times its size in read mode
            // (the desktop's read-mode lines are tighter than the editor's).
            if f.line_height.is_some() {
                f.line_height = Some(f.font_id.size * 1.2);
            }
            // Collapse: a space after a space takes no room.
            let mut edge = edge;
            let mut piece = String::new();
            let mut piece_tiny = false;
            for c in text.chars() {
                let ws = c == ' ' || c == '\t';
                let t = ws && last_ws;
                if t != piece_tiny && !piece.is_empty() {
                    job.append(&std::mem::take(&mut piece), std::mem::take(&mut edge), if piece_tiny { tiny() } else { f.clone() });
                }
                piece_tiny = t;
                piece.push(if t { ' ' } else { c });
                last_ws = ws || (c == '\n');
            }
            if !piece.is_empty() {
                job.append(&piece, edge, if piece_tiny { tiny() } else { f });
            }
        }
        if cite_para && !rm {
            for sec in &mut job.sections {
                if sec.format.line_height.is_some() && sec.format.font_id.size > 0.11 {
                    sec.format.line_height = Some(self.px(base_pt).max(sec.format.font_id.size) * lf);
                }
            }
        }
        job
    }

    /// A table cell as one text: its paragraphs, a line break between each. A
    /// header cell is bold.
    pub fn cell_job(&self, cell: &cardmirror_core::tablegrid::Cell, wrap: f32) -> LayoutJob {
        let mut out: Option<LayoutJob> = None;
        for p in &cell.paras {
            let mut p = std::borrow::Cow::Borrowed(p);
            if cell.header {
                p.to_mut().runs.iter_mut().for_each(|r| r.marks.bold = true);
            }
            let job = self.layout_job_inner(&p, wrap, false, None, &[]);
            let Some(out) = &mut out else {
                out = Some(LayoutJob { halign: Align::LEFT, ..job });
                continue;
            };
            let f = job.sections.first().map(|s| s.format.clone()).unwrap_or_default();
            out.append("\n", 0.0, TextFormat { background: Color32::TRANSPARENT, underline: Stroke::NONE, strikethrough: Stroke::NONE, ..f });
            let at = out.text.len();
            out.text.push_str(&job.text);
            out.sections.extend(job.sections.into_iter().map(|mut s| {
                s.byte_range = s.byte_range.start + at..s.byte_range.end + at;
                s
            }));
        }
        out.unwrap_or_default()
    }

    /// Char ranges to draw emphasis boxes around. In read mode only kept
    /// text is boxed, and hidden text between two kept stretches ends the
    /// box (the desktop draws no border around hidden emphasis).
    pub fn emphasis_spans(&self, p: &Para, hidden: Option<&[bool]>) -> Vec<(usize, usize)> {
        if !self.typo.emphasis_box {
            return Vec::new();
        }
        let mut at = 0usize;
        let mut span: Option<(usize, usize)> = None;
        let mut boxes = Vec::new();
        for (ri, r) in p.runs.iter().enumerate() {
            let n = r.text.chars().count();
            let hid = hidden.is_some_and(|h| h.get(ri).copied().unwrap_or(false));
            if hid {
                boxes.extend(span.take());
            } else if r.marks.evidence == Some(Evidence::Emphasis) && n > 0 {
                span = Some(match span {
                    Some((a, b)) if b == at => (a, at + n),
                    Some(s) => {
                        boxes.push(s);
                        (at, at + n)
                    }
                    None => (at, at + n),
                });
            }
            at += n;
        }
        boxes.extend(span);
        // Spaces at a box's ends sit outside it, as the desktop's collapsed
        // whitespace does.
        if hidden.is_some() {
            let chars: Vec<char> = p.runs.iter().flat_map(|r| r.text.chars()).collect();
            boxes = boxes
                .into_iter()
                .filter_map(|(mut a, mut b)| {
                    while a < b && chars[a] == ' ' {
                        a += 1;
                    }
                    while b > a && chars[b - 1] == ' ' {
                        b -= 1;
                    }
                    (b > a).then_some((a, b))
                })
                .collect();
        }
        boxes
    }

    /// An override color for `stored` (`overrideHighlightSlots`): one slot
    /// takes every color; with more, the most used color gets the first, the
    /// next the second, the rest the last.
    fn slot_color(&self, slots: &[String], rank: &[String], stored: &str) -> Option<Color32> {
        let n = slots.len();
        if n == 0 {
            return None;
        }
        let at = rank.iter().position(|r| r.eq_ignore_ascii_case(stored)).unwrap_or(usize::MAX).min(n - 1);
        hex(&slots[at])
    }

    /// The emphasis box's line: 1 pt, cut to whole pixels as a browser does.
    pub fn box_line(&self) -> f32 {
        if !self.typo.emphasis_box {
            return 0.0;
        }
        (self.typo.emphasis_box_pt * 4.0 / 3.0 * self.zoom).floor().max(1.0)
    }

    /// The pocket's box line (`pocketBoxSize`), 0 when the box is off.
    pub fn pocket_line(&self) -> f32 {
        if self.typo.pocket_box { (self.typo.pocket_box_pt * 4.0 / 3.0 * self.zoom).max(1.0) } else { 0.0 }
    }

    /// A mark pill's type size (`0.66em` of the body text).
    pub fn pill_size(&self) -> f32 {
        self.px(self.body_pt) * 0.66
    }

    /// Room a mark's pill takes on its line, margins included.
    pub fn pill_width(&self, text: &str) -> f32 {
        // Digits are 0.606 em wide in the UI font's tabular figures, the colon 0.604 em with its spacing.
        let em = self.pill_size();
        let w: f32 = pill_time(text).chars().map(|c| if c.is_ascii_digit() { 0.6494 } else { 0.4336 }).sum();
        em * (0.1 + 0.4 + 0.95 + 0.25 + w + 0.5 + 0.25) + 2.0
    }

    /// A footnote number's face, and the width kept for it (`<sup>`: the
    /// text's own weight, `font-size: smaller`, 1 px either side).
    pub fn note_look(&self, kind: Kind, m: &Marks, label: &str) -> (FontId, f32) {
        let mut f = self.format(kind, m, self.run_pt(kind, m), false).font_id;
        f.size *= 0.83;
        let ems: f32 = label.chars().map(|c| if c == 'i' { 0.29 } else { 0.51 }).sum();
        let w = ems * f.size + 2.0;
        (f, w)
    }

    /// On-screen size of a picture, scaled down to fit the text column.
    pub fn image_size(&self, img: &cardmirror_core::Image, wrap: f32) -> (f32, f32) {
        let (w, h) = img.size_px();
        let (mut w, mut h) = (w * self.zoom, h * self.zoom);
        let max_w = (wrap - 4.0).max(40.0);
        if w > max_w {
            h *= max_w / w;
            w = max_w;
        }
        (w.max(4.0), h.max(4.0))
    }

    pub fn format(&self, kind: Kind, m: &Marks, base_pt: f32, _read_mode: bool) -> TextFormat {
        let pal = self.palette();
        let structural = kind.bold_by_default();
        let t = &self.typo;
        let styled = match m.evidence {
            Some(Evidence::Cite) => !self.unbold_cites,
            Some(Evidence::Emphasis) => t.emphasis_bold,
            Some(Evidence::Underline) => t.underline_bold,
            _ => false,
        };
        let undertag = m.undertag || kind == Kind::Undertag;
        let bold = (structural || m.bold || styled || (undertag && t.undertag_bold)) && !m.bold_off;
        let italic = m.italic || (undertag && t.undertag_italic) || (m.evidence == Some(Evidence::Emphasis) && t.emphasis_italic);
        let mut pt = match m.evidence {
            Some(Evidence::Cite) if kind == Kind::Normal => self.cite_pt,
            _ => base_pt,
        };
        let is_plain_body = kind == Kind::Normal
            && m.evidence.is_none()
            && !m.underline_direct
            && !m.bold
            && m.highlight.is_none();
        if is_plain_body && m.size.is_none() {
            pt *= self.small_body_ratio;
        }
        if let Some(hp) = m.size {
            pt = hp as f32 / 2.0;
        } else if m.pilcrow {
            pt = 6.0;
        }
        let mut valign = Align::BOTTOM;
        if m.superscript || m.subscript {
            pt *= 0.65;
            valign = if m.superscript { Align::TOP } else { Align::BOTTOM };
        }
        let size = self.px(pt);
        // `--pmd-color-analytic` / `--pmd-color-undertag`.
        // `--pmd-color-analytic` / `--pmd-color-undertag`: the Style colors,
        // a lighter built-in pair on a dark document.
        let dark = self.doc_dark();
        let (an, ut) = if dark && self.colors.analytic.eq_ignore_ascii_case("#1F3864") { (Color32::from_rgb(0x8A, 0xA9, 0xD1), Color32::from_rgb(0x8F, 0xB3, 0x77)) } else { (hex(&self.colors.analytic).unwrap_or(Color32::from_rgb(0x1F, 0x38, 0x64)), hex(&self.colors.undertag).unwrap_or(Color32::from_rgb(0x38, 0x56, 0x23))) };
        let mut color = match kind {
            Kind::Analytic => an,
            Kind::Undertag => ut,
            _ if m.undertag => ut,
            _ => pal.text,
        };
        if let Some(c) = m.color.as_deref().and_then(hex) {
            // The reading marker's red shows in the Style color.
            color = if m.color.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(cardmirror_core::edit::READING_MARKER_COLOR)) { hex(&self.colors.reading_marker).unwrap_or(c) } else { c };
        }
        if m.link.is_some() {
            color = pal.link;
        }
        let mut background = Color32::TRANSPARENT;
        if let Some(c) = m.shading.as_deref().and_then(hex) {
            background = c;
        }
        if self.override_shading && m.shading.is_some() {
            background = self.slot_color(&self.shading_slots, &self.rank.1, m.shading.as_deref().unwrap_or_default()).unwrap_or(background);
        }
        if let Some(h) = m.highlight.as_deref() {
            if let Some(c) = highlight_hex(h).and_then(hex) {
                if !h.eq_ignore_ascii_case("white") && !h.eq_ignore_ascii_case("none") {
                    background = if self.override_highlight { self.slot_color(&self.highlight_slots, &self.rank.0, h).unwrap_or(c) } else { c };
                }
            }
        }
        // Text after a reading marker is red even on a highlight (the desktop's
        // `.pmd-unread` colour is `!important`).
        let marker_red = m.color.as_deref().is_some_and(|c| c.eq_ignore_ascii_case(cardmirror_core::edit::READING_MARKER_COLOR));
        if background != Color32::TRANSPARENT && !marker_red {
            // Text on a highlight follows the highlight's brightness, not the theme.
            color = if luma(background) < 0.4 { Color32::WHITE } else { Color32::BLACK };
        }
        // With the dot cue on, the editor paints a background color itself,
        // fill then dots, under the text (the desktop's CSS background-image
        // sits under glyphs and emphasis borders alike).
        let highlighted = m.highlight.as_deref().is_some_and(|h| !h.eq_ignore_ascii_case("white") && !h.eq_ignore_ascii_case("none"));
        if self.distinguish_shading && !highlighted && m.shading.is_some() {
            background = Color32::TRANSPARENT;
        }
        let underlined = m.evidence == Some(Evidence::Underline)
            || m.evidence == Some(Evidence::Emphasis)
            || (m.evidence == Some(Evidence::Cite) && self.typo.cite_underlined)
            || m.underline_direct
            || m.link.is_some();
        // Emphasis has a normal underline; its box is drawn by the editor.
        let stroke_w = if self.typo.underline_pt > 0.0 { self.px(self.typo.underline_pt) } else { self.zoom };
        // Underlines stay the body text's color unless they follow the font's
        // (on a highlight the text's own color already is the readable one).
        let line_color = if self.underline_follows_color || background != Color32::TRANSPARENT || m.link.is_some() { color } else { pal.text };
        // The desktop's line heights: 1.2 for headings (`--pmd-line-height-heading`),
        // 1.3 for everything else, on the paragraph's own size (a smaller run
        // doesn't shrink the line; a larger one grows it).
        // A subscript hangs from the line's foot instead of its baseline.
        let line_height = (!m.subscript).then(|| self.px(base_pt).max(size) * self.line_factor(kind));
        TextFormat {
            font_id: FontId::new(size, fonts::family(bold, italic)),
            line_height,
            color,
            background,
            italics: false,
            underline: if underlined { Stroke::new(stroke_w, line_color) } else { Stroke::NONE },
            strikethrough: if m.strike { Stroke::new(1.0 * self.zoom, color) } else { Stroke::NONE },
            valign,
            expand_bg: 0.0,
            ..Default::default()
        }
    }
}

pub fn hex(s: &str) -> Option<Color32> {
    if s.len() != 6 {
        return None;
    }
    let v = u32::from_str_radix(s, 16).ok()?;
    Some(Color32::from_rgb((v >> 16) as u8, (v >> 8) as u8, v as u8))
}

/// The one font color a whole heading has, if it isn't black
/// (`wholeHeadingFontColor`).
pub fn whole_color(p: &Para) -> Option<&str> {
    let mut runs = p.runs.iter().filter(|r| !r.text.is_empty() && r.image.is_none());
    let c = runs.next()?.marks.color.as_deref().filter(|c| !c.trim_start_matches('#').bytes().all(|b| b == b'0'))?;
    runs.all(|r| r.marks.color.as_deref().is_some_and(|o| o.eq_ignore_ascii_case(c))).then_some(c)
}

pub fn luma(c: Color32) -> f32 {
    (0.299 * c.r() as f32 + 0.587 * c.g() as f32 + 0.114 * c.b() as f32) / 255.0
}

#[cfg(test)]
mod option_tests {
    use super::*;
    use cardmirror_core::model::{Marks, Run};

    fn heading(parts: &[(&str, Option<&str>)]) -> Para {
        let mut p = Para::text_para(Kind::Tag, "");
        p.runs = parts.iter().map(|(t, c)| Run::new(*t, Marks { color: c.map(String::from), ..Default::default() })).collect();
        p
    }

    #[test]
    fn a_number_takes_its_headings_color() {
        let mut d = Display::default();
        let red = heading(&[("One ", Some("C00000")), ("card", Some("c00000"))]);
        assert_eq!(d.number_color(&red), Color32::from_rgb(0x1F, 0x4E, 0x9C));
        d.num_match = true;
        assert_eq!(d.number_color(&red), Color32::from_rgb(0xC0, 0, 0));
        let text = d.palette().text;
        for p in [heading(&[("One ", Some("C00000")), ("card", None)]), heading(&[("x", Some("000000"))]), heading(&[])] {
            assert_eq!(d.number_color(&p), text);
        }
    }

    #[test]
    fn the_text_columns_cap_and_side() {
        let mut d = Display::default();
        assert_eq!(d.text_cap(), f32::MAX);
        d.max_text_px = 600;
        d.zoom = 1.5;
        assert_eq!(d.text_cap(), 900.0);
        for (v, side) in [("left", 0.0), ("center", 0.5), ("right", 1.0)] {
            d.text_align = v.into();
            assert_eq!(d.text_side(), side);
        }
    }
}
