//! Document model.
//!
//! The TypeScript editor keeps a ProseMirror tree (card → tag + body
//! slots). Here the document is a flat list of paragraphs, which is what
//! Word stores and what a text editor wants to walk. The card structure is
//! derived, the same way the TS importer derives it: a Tag starts a card,
//! and the body paragraphs after it belong to that card until the next
//! heading-level paragraph. See [`Doc::outline`] and `native.rs`, which
//! rebuilds the nested shape when writing `.cmir`.

use std::sync::atomic::{AtomicU64, Ordering};

/// Paragraph kind. Maps 1:1 to a Verbatim paragraph style.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Kind {
    /// Heading 1 ("Pocket").
    Pocket,
    /// Heading 2 ("Hat").
    Hat,
    /// Heading 3 ("Block").
    Block,
    /// Heading 4 ("Tag"). Starts a card.
    Tag,
    /// Advanced Verbatim "Analytic" paragraph.
    Analytic,
    /// Advanced Verbatim "Undertag" paragraph.
    Undertag,
    /// Unstyled body text (Word's Normal). A Normal paragraph holding cite
    /// runs is the card's cite paragraph; any other is card body.
    Normal,
    /// A block we keep verbatim but can't edit yet (tables). `raw` on the
    /// paragraph holds the original OOXML.
    Raw,
}

impl Kind {
    /// Outline level for the navigation panel, if this kind is a heading.
    pub fn outline_level(self) -> Option<u8> {
        match self {
            Kind::Pocket => Some(1),
            Kind::Hat => Some(2),
            Kind::Block => Some(3),
            Kind::Tag => Some(4),
            Kind::Analytic => Some(4),
            _ => None,
        }
    }

    /// Kinds that carry a stable heading id (bookmarked on export).
    pub fn is_heading(self) -> bool {
        matches!(self, Kind::Pocket | Kind::Hat | Kind::Block | Kind::Tag | Kind::Analytic)
    }

    /// Structural slots use direct underline instead of the named
    /// "Underline" character style (ARCHITECTURE.md §4, "Underline is
    /// dual-encoded").
    pub fn is_structural(self) -> bool {
        !matches!(self, Kind::Normal | Kind::Raw)
    }

    /// Bold by default (styles render bold, so un-bolding needs `bold_off`).
    pub fn bold_by_default(self) -> bool {
        matches!(self, Kind::Pocket | Kind::Hat | Kind::Block | Kind::Tag)
    }

    /// Word paragraph style id written on export.
    pub fn pstyle(self) -> Option<&'static str> {
        match self {
            Kind::Pocket => Some("Heading1"),
            Kind::Hat => Some("Heading2"),
            Kind::Block => Some("Heading3"),
            Kind::Tag => Some("Heading4"),
            Kind::Analytic => Some("Analytic"),
            Kind::Undertag => Some("Undertag"),
            Kind::Normal | Kind::Raw => None,
        }
    }

    pub fn label(self) -> &'static str {
        match self {
            Kind::Pocket => "Pocket",
            Kind::Hat => "Hat",
            Kind::Block => "Block",
            Kind::Tag => "Tag",
            Kind::Analytic => "Analytic",
            Kind::Undertag => "Undertag",
            Kind::Normal => "Normal",
            Kind::Raw => "Table",
        }
    }
}

/// A card's numbering role (`numRole`): the skeleton numbers are derived from.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, Hash)]
pub enum NumRole {
    #[default]
    None,
    Number,
    Sub,
}

/// The displayed number of a card: "1", "2"… or "a", "b"…
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct NumLabel {
    pub sub: bool,
    pub value: u32,
}

impl NumLabel {
    pub fn text(&self) -> String {
        if self.sub { to_letters(self.value) } else { self.value.to_string() }
    }
}

/// Bijective base-26: 1→a, 26→z, 27→aa (`toLetters`).
pub fn to_letters(mut n: u32) -> String {
    let mut s = Vec::new();
    while n > 0 {
        let r = (n - 1) % 26;
        s.push(b'a' + r as u8);
        n = (n - 1) / 26;
    }
    if s.is_empty() {
        return "a".into();
    }
    s.reverse();
    String::from_utf8(s).unwrap()
}

/// The three mutually exclusive named "evidence" styles.
#[derive(Clone, Copy, Debug, PartialEq, Eq, Hash)]
pub enum Evidence {
    /// rStyle `Style13ptBold` ("Cite").
    Cite,
    /// rStyle `StyleUnderline` + direct `<w:u>`.
    Underline,
    /// rStyle `Emphasis`.
    Emphasis,
}

/// Inline formatting on a run. Mirrors the TS mark set
/// (`src/schema/marks.ts`), minus comments, images and pilcrow markers,
/// which are not ported yet.
#[derive(Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct Marks {
    pub evidence: Option<Evidence>,
    pub undertag: bool,
    pub analytic: bool,
    /// Direct underline (structural slots).
    pub underline_direct: bool,
    pub bold: bool,
    /// Explicit `<w:b w:val="0"/>`, for un-bolding text in a bold-by-default
    /// paragraph. Never set together with `bold`.
    pub bold_off: bool,
    pub italic: bool,
    pub strike: bool,
    pub superscript: bool,
    pub subscript: bool,
    /// OOXML highlight name (`yellow`, `cyan`, …).
    pub highlight: Option<String>,
    /// Shading fill, 6-digit hex.
    pub shading: Option<String>,
    /// Font color, 6-digit hex.
    pub color: Option<String>,
    /// Font size in half-points.
    pub size: Option<u32>,
    pub font: Option<String>,
    pub link: Option<String>,
    /// Comment threads covering this text (thread ids, sorted).
    pub comments: Vec<String>,
    /// The 6 pt `¶` Condense leaves at an old paragraph break
    /// (`pilcrow_marker`, non-inclusive).
    pub pilcrow: bool,
}

impl Marks {
    pub fn is_plain(&self) -> bool {
        *self == Marks::default()
    }

    /// Marks a character typed right after this run inherits. Links are
    /// not inclusive at their end in the TS editor; everything else is.
    pub fn for_typing(&self) -> Marks {
        let mut m = self.clone();
        m.link = None;
        m.comments.clear();
        m.pilcrow = false;
        m
    }

    /// Whether this text is read aloud in read mode: highlighted with a
    /// visible color (`white`/`none` count as unhighlighted).
    pub fn is_highlighted(&self) -> bool {
        match self.highlight.as_deref() {
            None => false,
            Some(c) => !c.eq_ignore_ascii_case("white") && !c.eq_ignore_ascii_case("none"),
        }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Run {
    pub text: String,
    pub marks: Marks,
    /// An inline picture. Its run's text is the single char
    /// [`IMAGE_CHAR`], so positions stay one char per image.
    pub image: Option<std::sync::Arc<Image>>,
    /// A footnote or endnote reference; its text is one [`IMAGE_CHAR`].
    pub note: Option<std::sync::Arc<Note>>,
}

/// Footnote / endnote (`footnote` node + `FootnoteContent` in
/// `src/schema/footnotes.ts`): the body as paragraphs of simple runs.
#[derive(Clone, Debug, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct Note {
    pub endnote: bool,
    pub content: Vec<Vec<NoteRun>>,
}

#[derive(Clone, Debug, Default, PartialEq, Eq, serde::Serialize, serde::Deserialize)]
pub struct NoteRun {
    pub text: String,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub bold: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub italic: bool,
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub underline: bool,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub link: Option<String>,
}

impl Note {
    pub fn plain_text(&self) -> String {
        self.content.iter().map(|p| p.iter().map(|r| r.text.as_str()).collect::<String>()).collect::<Vec<_>>().join("\n")
    }

    /// Plain text back to a body, one run per non-empty line
    /// (`plainTextToFootnoteContent`).
    pub fn from_plain(endnote: bool, text: &str) -> Note {
        let lines: Vec<&str> = text.split('\n').collect();
        let n = lines.len();
        let content = lines
            .into_iter()
            .enumerate()
            .filter(|(i, l)| !l.is_empty() || (*i > 0 && *i < n - 1))
            .map(|(_, l)| if l.is_empty() { vec![] } else { vec![NoteRun { text: l.to_string(), ..Default::default() }] })
            .collect();
        Note { endnote, content }
    }
}

/// Object replacement character: the text of an image run.
pub const IMAGE_CHAR: char = '\u{FFFC}';

/// Inline picture (`image` node in `src/schema/nodes.ts`).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Image {
    pub data: Vec<u8>,
    pub content_type: String,
    /// Size in EMU (914,400 per inch). 0 = unknown.
    pub width_emu: u64,
    pub height_emu: u64,
    pub alt: String,
}

impl Image {
    pub const EMU_PER_PX: f64 = 9525.0;

    /// Display size in CSS px at 96 dpi, with a fallback for unknown sizes.
    pub fn size_px(&self) -> (f32, f32) {
        let w = if self.width_emu > 0 { self.width_emu as f64 / Self::EMU_PER_PX } else { 384.0 };
        let h = if self.height_emu > 0 { self.height_emu as f64 / Self::EMU_PER_PX } else { 288.0 };
        (w as f32, h as f32)
    }

    pub fn extension(&self) -> &'static str {
        match self.content_type.as_str() {
            "image/png" => "png",
            "image/jpeg" => "jpeg",
            "image/gif" => "gif",
            "image/bmp" => "bmp",
            "image/svg+xml" => "svg",
            "image/webp" => "webp",
            "image/tiff" => "tiff",
            "image/x-emf" => "emf",
            "image/x-wmf" => "wmf",
            _ => "bin",
        }
    }

    /// Content type for a file extension (media part or dropped file).
    pub fn content_type_for(path: &str) -> Option<&'static str> {
        let ext = path.rsplit('.').next()?.to_ascii_lowercase();
        Some(match ext.as_str() {
            "png" => "image/png",
            "jpg" | "jpeg" | "jpe" => "image/jpeg",
            "gif" => "image/gif",
            "bmp" => "image/bmp",
            "svg" => "image/svg+xml",
            "webp" => "image/webp",
            "tif" | "tiff" => "image/tiff",
            "emf" => "image/x-emf",
            "wmf" => "image/x-wmf",
            _ => return None,
        })
    }
}

impl Run {
    pub fn new(text: impl Into<String>, marks: Marks) -> Self {
        Run { text: text.into(), marks, image: None, note: None }
    }
    pub fn plain(text: impl Into<String>) -> Self {
        Run { text: text.into(), marks: Marks::default(), image: None, note: None }
    }
    pub fn note(note: Note, marks: Marks) -> Self {
        Run { text: IMAGE_CHAR.to_string(), marks, image: None, note: Some(std::sync::Arc::new(note)) }
    }

    /// An atom (picture or note): never merged with neighbours.
    pub fn is_atom(&self) -> bool {
        self.image.is_some() || self.note.is_some()
    }

    pub fn image(img: Image, marks: Marks) -> Self {
        Run { text: IMAGE_CHAR.to_string(), marks, image: Some(std::sync::Arc::new(img)), note: None }
    }
}

static NEXT_REV: AtomicU64 = AtomicU64::new(1);

/// A fresh revision number. Every mutation of a paragraph stamps one so
/// views can cache layout per paragraph.
pub fn next_rev() -> u64 {
    NEXT_REV.fetch_add(1, Ordering::Relaxed)
}

#[derive(Clone, Debug)]
pub struct Para {
    pub kind: Kind,
    /// Stable heading id (UUID), for heading kinds.
    pub id: Option<String>,
    /// Left indent in dxa (1440 = 1 inch).
    pub indent: u32,
    /// `<w:spacing>` attributes, re-emitted as-is.
    pub spacing: Vec<(String, String)>,
    /// `<w:jc>` value, re-emitted as-is.
    pub align: Option<String>,
    pub runs: Vec<Run>,
    /// Original OOXML for [`Kind::Raw`] blocks.
    pub raw: Option<String>,
    /// Plain-text label shown for a raw block.
    pub raw_label: String,
    /// Cell text of a raw table, row by row. Used to rebuild the table in
    /// the other file format when only one original form is held.
    pub table: Vec<Vec<String>>,
    /// Merged cells of an edited table: `(colspan, rowspan)` per cell of
    /// `table`, `(0, 0)` for a covered one. Empty when no cell is merged.
    pub table_spans: crate::tablegrid::Spans,
    /// Original formatted content of an edited table's cells (see `tablegrid::Frag`).
    pub table_frag: crate::tablegrid::Frags,
    /// Original ProseMirror JSON of a raw block that came from `.cmir`.
    pub raw_json: Option<String>,
    /// The linked copy (or live view) this paragraph belongs to, if any.
    pub zone: Option<u32>,
    /// Card numbering role (Tag / Analytic paragraphs: the card's).
    pub num_role: NumRole,
    /// `numRestart`: on a card, "start the count over here" (default off);
    /// on a Block, false = "continue the count through" (default restart).
    pub num_restart: bool,
    /// Starred in the outline (hat / block / tag / analytic headings).
    pub starred: bool,
    /// Changes whenever the paragraph changes. Not part of equality.
    pub rev: u64,
}

impl PartialEq for Para {
    fn eq(&self, o: &Self) -> bool {
        self.kind == o.kind
            && self.id == o.id
            && self.indent == o.indent
            && self.spacing == o.spacing
            && self.align == o.align
            && self.runs == o.runs
            && self.raw == o.raw
            && self.raw_json == o.raw_json
            && self.table == o.table
            && self.table_spans == o.table_spans
            && self.num_role == o.num_role
            && self.num_restart == o.num_restart
            && self.zone == o.zone
            && self.starred == o.starred
    }
}

impl Para {
    pub fn new(kind: Kind, runs: Vec<Run>) -> Self {
        let mut p = Para {
            kind,
            id: None,
            indent: 0,
            spacing: Vec::new(),
            align: None,
            runs,
            raw: None,
            raw_label: String::new(),
            table: Vec::new(),
            table_spans: Vec::new(),
            table_frag: Vec::new(),
            raw_json: None,
            num_role: NumRole::None,
            num_restart: kind == Kind::Block,
            starred: false,
            zone: None,
            rev: next_rev(),
        };
        if kind.is_heading() {
            p.id = Some(new_heading_id());
        }
        p.normalize();
        p
    }

    pub fn text_para(kind: Kind, text: &str) -> Self {
        Para::new(kind, vec![Run::plain(text)])
    }

    /// A table kept as-is. `xml` is the original `<w:tbl>` when it came
    /// from a .docx; `json` the original node when it came from .cmir.
    pub fn table(xml: Option<String>, json: Option<String>, cells: Vec<Vec<String>>) -> Self {
        let mut p = Para::new(Kind::Raw, Vec::new());
        p.raw = xml;
        p.raw_json = json;
        p.raw_label = cells.iter().map(|r| r.join(" | ")).collect::<Vec<_>>().join("\n");
        p.table = cells;
        p
    }

    /// What read mode keeps of a table: its highlighted cell text, joined by
    /// spaces. Empty for a table that was edited here (its formatting is gone).
    pub fn table_read_text(&self) -> String {
        if self.kind != Kind::Raw || self.table.is_empty() {
            return String::new();
        }
        crate::tablegrid::read_text(self.raw.as_deref(), self.raw_json.as_deref()).join(" ")
    }

    /// Replace a table's cells. The original XML / JSON is dropped, so saves
    /// rebuild the table from this text (formatting inside cells is lost).
    pub fn set_grid(&mut self, cells: Vec<Vec<String>>) {
        self.raw = None;
        self.raw_json = None;
        self.raw_label = cells.iter().map(|r| r.join(" | ")).collect::<Vec<_>>().join("\n");
        self.table = cells;
        self.table_spans.clear();
        self.table_frag.clear();
    }

    /// The table with its merged cells: edited ones from `table_spans`, an
    /// untouched one from its original XML or JSON.
    pub fn table_grid(&self) -> Option<crate::tablegrid::Grid> {
        use crate::tablegrid::Grid;
        if self.kind != Kind::Raw || self.table.is_empty() {
            return None;
        }
        let mut g = if !self.table_spans.is_empty() {
            Grid { text: self.table.clone(), spans: self.table_spans.clone(), frag: Vec::new() }
        } else {
            let parsed = self.raw.as_deref().and_then(Grid::from_xml).or_else(|| self.raw_json.as_deref().and_then(Grid::from_json));
            parsed.unwrap_or_else(|| Grid::plain(self.table.clone()))
        };
        if g.frag.is_empty() {
            g.frag = self.table_frag.clone();
        }
        Some(g)
    }

    /// Replace the table with an edited grid; saves rebuild it from this.
    pub fn set_table_grid(&mut self, g: crate::tablegrid::Grid) {
        self.raw = None;
        self.raw_json = None;
        self.raw_label = g.text.iter().map(|r| r.join(" | ")).collect::<Vec<_>>().join("\n");
        self.table_spans = if g.has_spans() { g.spans } else { Vec::new() };
        self.table_frag = g.frag;
        self.table = g.text;
    }

    pub fn text(&self) -> String {
        self.runs.iter().map(|r| r.text.as_str()).collect()
    }

    /// Length in chars (the editor's position unit).
    pub fn len(&self) -> usize {
        self.runs.iter().map(|r| r.text.chars().count()).sum()
    }

    pub fn is_empty(&self) -> bool {
        self.runs.iter().all(|r| r.text.is_empty())
    }

    pub fn has_cite(&self) -> bool {
        self.runs
            .iter()
            .any(|r| r.marks.evidence == Some(Evidence::Cite) && !r.text.trim().is_empty())
    }

    pub fn touch(&mut self) {
        self.rev = next_rev();
    }

    /// Merge adjacent runs with equal marks, drop empty runs, and keep the
    /// structural/body underline invariant.
    pub fn normalize(&mut self) {
        let structural = self.kind.is_structural();
        let mut out: Vec<Run> = Vec::with_capacity(self.runs.len());
        for mut r in self.runs.drain(..) {
            if r.text.is_empty() {
                continue;
            }
            if structural && r.marks.evidence == Some(Evidence::Underline) {
                r.marks.evidence = None;
                r.marks.underline_direct = true;
            } else if !structural && r.marks.underline_direct && r.marks.evidence.is_none() {
                r.marks.underline_direct = false;
                r.marks.evidence = Some(Evidence::Underline);
            }
            if r.marks.bold && r.marks.bold_off {
                r.marks.bold_off = false;
            }
            match out.last_mut() {
                Some(last) if last.marks == r.marks && !last.is_atom() && !r.is_atom() => {
                    last.text.push_str(&r.text)
                }
                _ => out.push(r),
            }
        }
        self.runs = out;
        self.touch();
    }

    /// Marks at a char offset, as typing there would inherit them: the char
    /// before the offset, or the first char when at the start.
    pub fn marks_at(&self, at: usize) -> Marks {
        let mut pos = 0;
        let mut prev: Option<&Run> = None;
        for r in &self.runs {
            let n = r.text.chars().count();
            if at > pos && at <= pos + n {
                return r.marks.for_typing();
            }
            if at == 0 && pos == 0 {
                return r.marks.for_typing();
            }
            pos += n;
            prev = Some(r);
        }
        prev.map(|r| r.marks.for_typing()).unwrap_or_default()
    }

    /// Split runs so a run boundary falls at `at`; returns the index of the
    /// first run at or after `at`.
    pub(crate) fn split_at(&mut self, at: usize) -> usize {
        let mut pos = 0;
        for i in 0..self.runs.len() {
            let n = self.runs[i].text.chars().count();
            if at == pos {
                return i;
            }
            if at < pos + n {
                let byte = char_to_byte(&self.runs[i].text, at - pos);
                let tail = self.runs[i].text.split_off(byte);
                let marks = self.runs[i].marks.clone();
                self.runs.insert(i + 1, Run::new(tail, marks));
                return i + 1;
            }
            pos += n;
        }
        self.runs.len()
    }
}

pub fn char_to_byte(s: &str, chars: usize) -> usize {
    s.char_indices().nth(chars).map(|(b, _)| b).unwrap_or(s.len())
}

pub fn new_heading_id() -> String {
    uuid::Uuid::new_v4().to_string()
}

/// Docx bookmark prefix carrying a heading id (`src/schema/ids.ts`).
pub const HEADING_BOOKMARK_PREFIX: &str = "pmd-heading-";

/// One comment (`Comment` in `src/editor/comments-plugin.ts`); field
/// names match the TS JSON so `.cmir` threads map straight across.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Comment {
    pub id: String,
    #[serde(default)]
    pub author: String,
    #[serde(default)]
    pub initials: String,
    /// ISO 8601.
    #[serde(default)]
    pub date: String,
    #[serde(default)]
    pub text: String,
    /// "human" or "ai".
    #[serde(default = "human")]
    pub kind: String,
    #[serde(rename = "parentId", default)]
    pub parent_id: Option<String>,
    /// Meaningful on a thread's root comment only.
    #[serde(default, skip_serializing_if = "std::ops::Not::not")]
    pub resolved: bool,
}

fn human() -> String {
    "human".into()
}

/// A comment thread: root first, then replies in order. `id` is the root
/// comment's id, and what [`Marks::comments`] holds.
#[derive(Clone, Debug, PartialEq, serde::Serialize, serde::Deserialize)]
pub struct Thread {
    pub id: String,
    pub comments: Vec<Comment>,
}

impl Thread {
    pub fn resolved(&self) -> bool {
        self.comments.first().is_some_and(|c| c.resolved)
    }
}

/// A linked copy (`transclusion_ref`) or live view (`self_ref`): a run of
/// paragraphs mirroring a section of another file or of this document.
/// Attribute names match the TS node so `.cmir` stays compatible.
#[derive(Clone, Debug, PartialEq, Default, serde::Serialize, serde::Deserialize)]
pub struct Zone {
    #[serde(skip)]
    pub id: u32,
    /// `self_ref`: a read-only live view of a section of this document.
    #[serde(skip)]
    pub live_view: bool,
    #[serde(default)]
    pub source_ref: String,
    #[serde(default = "doc_base")]
    pub source_ref_base: String,
    #[serde(default)]
    pub source_heading_id: String,
    #[serde(default)]
    pub source_abs: String,
    #[serde(default)]
    pub source_content_hash: String,
    #[serde(default)]
    pub source_shape_hash: String,
    #[serde(default)]
    pub last_refreshed: f64,
    #[serde(default)]
    pub source_label: String,
}

fn doc_base() -> String {
    "doc".into()
}

/// `source_ref` of a linked copy whose source is in this document.
pub const SELF_SOURCE_REF: &str = " self";

impl Zone {
    pub fn in_doc(&self) -> bool {
        self.live_view || self.source_ref == SELF_SOURCE_REF
    }
}

#[derive(Clone, Debug, PartialEq)]
pub struct Doc {
    pub paras: Vec<Para>,
    /// Stable per-document UUID from `.cmir`, kept across saves.
    pub doc_id: Option<String>,
    /// Namespace prefixes declared on the source `<w:document>`, so tables
    /// kept as raw OOXML stay valid when re-emitted.
    pub raw_namespaces: Vec<(String, String)>,
    pub threads: Vec<Thread>,
    pub zones: Vec<Zone>,
}

impl Default for Doc {
    fn default() -> Self {
        Doc { paras: vec![Para::new(Kind::Normal, Vec::new())], doc_id: None, raw_namespaces: Vec::new(), threads: Vec::new(), zones: Vec::new() }
    }
}

/// One entry in the navigation outline.
#[derive(Clone, Debug, PartialEq)]
pub struct OutlineItem {
    pub para: usize,
    pub level: u8,
    pub kind: Kind,
    pub title: String,
}

impl Doc {
    pub fn new(paras: Vec<Para>) -> Self {
        let mut d = Doc { paras, doc_id: None, raw_namespaces: Vec::new(), threads: Vec::new(), zones: Vec::new() };
        d.ensure_nonempty();
        d
    }

    pub fn ensure_nonempty(&mut self) {
        if self.paras.is_empty() {
            self.paras.push(Para::new(Kind::Normal, Vec::new()));
        }
    }

    pub fn outline(&self) -> Vec<OutlineItem> {
        self.paras
            .iter()
            .enumerate()
            .filter_map(|(i, p)| {
                p.kind.outline_level().map(|level| OutlineItem {
                    para: i,
                    level,
                    kind: p.kind,
                    title: p.text(),
                })
            })
            .collect()
    }

    /// Paragraph index range of the card starting at the Tag/Analytic at
    /// `start`: that paragraph plus following body paragraphs.
    pub fn card_range(&self, start: usize) -> std::ops::Range<usize> {
        let mut end = start + 1;
        while end < self.paras.len() {
            match self.paras[end].kind {
                Kind::Normal | Kind::Undertag | Kind::Raw => end += 1,
                _ => break,
            }
        }
        start..end
    }

    /// Paragraph range of the section a heading heads: until the next
    /// heading at the same or a higher level.
    pub fn section_range(&self, start: usize) -> std::ops::Range<usize> {
        let Some(level) = self.paras[start].kind.outline_level() else {
            return start..start + 1;
        };
        if matches!(self.paras[start].kind, Kind::Tag | Kind::Analytic) {
            return self.card_range(start);
        }
        let mut end = start + 1;
        while end < self.paras.len() {
            if let Some(l) = self.paras[end].kind.outline_level() {
                if l <= level {
                    break;
                }
            }
            end += 1;
        }
        start..end
    }

    /// Card numbers by paragraph index (`computeNumbering`): Pocket and Hat
    /// reset the count, a Block resets unless it continues, a card's
    /// restart flag resets, a number resets its subs, `None` is skipped.
    pub fn numbering(&self) -> Vec<Option<NumLabel>> {
        let (mut num, mut sub) = (0u32, 0u32);
        self.paras
            .iter()
            .map(|p| match p.kind {
                Kind::Pocket | Kind::Hat => {
                    num = 0;
                    sub = 0;
                    None
                }
                Kind::Block => {
                    if p.num_restart {
                        num = 0;
                        sub = 0;
                    }
                    None
                }
                Kind::Tag | Kind::Analytic => {
                    if p.num_restart {
                        num = 0;
                        sub = 0;
                    }
                    match p.num_role {
                        NumRole::Number => {
                            num += 1;
                            sub = 0;
                            Some(NumLabel { sub: false, value: num })
                        }
                        NumRole::Sub => {
                            sub += 1;
                            Some(NumLabel { sub: true, value: sub })
                        }
                        NumRole::None => None,
                    }
                }
                _ => None,
            })
            .collect()
    }

    pub fn word_count(&self) -> usize {
        self.paras.iter().map(|p| p.text().split_whitespace().count()).sum()
    }

    /// Words in highlighted text: what gets read aloud.
    pub fn highlighted_word_count(&self) -> usize {
        let mut text = String::new();
        for p in &self.paras {
            for r in &p.runs {
                if r.marks.is_highlighted() {
                    text.push_str(&r.text);
                } else {
                    text.push(' ');
                }
            }
            text.push(' ');
        }
        text.split_whitespace().count()
    }

    pub fn zone(&self, id: u32) -> Option<&Zone> {
        self.zones.iter().find(|z| z.id == id)
    }

    /// Paragraph range of a zone (they're contiguous).
    pub fn zone_range(&self, id: u32) -> Option<std::ops::Range<usize>> {
        let a = self.paras.iter().position(|p| p.zone == Some(id))?;
        let b = self.paras.iter().rposition(|p| p.zone == Some(id))? + 1;
        Some(a..b)
    }

    pub fn new_zone_id(&self) -> u32 {
        self.zones.iter().map(|z| z.id).max().unwrap_or(0) + 1
    }

    /// Drop zones no paragraph belongs to any more.
    pub fn prune_zones(&mut self) {
        let used: Vec<u32> = self.paras.iter().filter_map(|p| p.zone).collect();
        self.zones.retain(|z| used.contains(&z.id));
    }

    /// The section under a heading (`extractSection`): a Tag / Analytic's
    /// whole card; a Pocket / Hat / Block's content without its header line.
    /// Returns (content, heading text, kind).
    pub fn extract_section(&self, heading_id: &str) -> Option<(Vec<Para>, String, Kind)> {
        let h = self.paras.iter().position(|p| p.kind.is_heading() && p.id.as_deref() == Some(heading_id))?;
        let kind = self.paras[h].kind;
        let r = self.section_range(h);
        let from = if matches!(kind, Kind::Tag | Kind::Analytic) { r.start } else { r.start + 1 };
        let label = self.paras[h].text().trim().to_string();
        Some((self.paras[from..r.end].to_vec(), if label.is_empty() { kind.label().to_string() } else { label }, kind))
    }

    /// Thread ids in order of first appearance in the text.
    pub fn thread_order(&self) -> Vec<String> {
        let mut seen: Vec<String> = Vec::new();
        for p in &self.paras {
            for r in &p.runs {
                for id in &r.marks.comments {
                    if !seen.contains(id) {
                        seen.push(id.clone());
                    }
                }
            }
        }
        seen
    }

    /// Threads still anchored to text, in text order (what gets saved).
    pub fn live_threads(&self) -> Vec<&Thread> {
        self.thread_order().iter().filter_map(|id| self.threads.iter().find(|t| &t.id == id)).collect()
    }

    /// The range a thread covers: first and last position carrying it.
    pub fn thread_range(&self, id: &str) -> Option<(crate::edit::Pos, crate::edit::Pos)> {
        let mut first = None;
        let mut last = None;
        for (i, p) in self.paras.iter().enumerate() {
            let mut at = 0;
            for r in &p.runs {
                let n = r.text.chars().count();
                if r.marks.comments.iter().any(|c| c == id) {
                    if first.is_none() {
                        first = Some(crate::edit::Pos::new(i, at));
                    }
                    last = Some(crate::edit::Pos::new(i, at + n));
                }
                at += n;
            }
        }
        Some((first?, last?))
    }

    /// Take in the comment threads that came with pasted paragraphs
    /// (`transformPasted` in `comment-clipboard.ts`): a thread new to this
    /// document joins it under its own id; one already here is duplicated
    /// under fresh ids (Word's behaviour) and the pasted anchors renamed. An
    /// anchor whose thread is neither here nor carried is dropped.
    pub fn adopt_pasted_threads(&mut self, paras: &mut [Para], carried: &[Thread]) {
        let mut rename: Vec<(String, String)> = Vec::new();
        let mut keep: Vec<String> = Vec::new();
        let used: Vec<String> = paras.iter().flat_map(|p| p.runs.iter()).flat_map(|r| r.marks.comments.iter().cloned()).collect();
        for id in used {
            if keep.contains(&id) || rename.iter().any(|(a, _)| *a == id) {
                continue;
            }
            match carried.iter().find(|t| t.id == id) {
                Some(t) if self.threads.iter().any(|x| x.id == id) => {
                    // `cloneThreadUnder`: every comment gets a fresh id.
                    let mut map: Vec<(String, String)> = Vec::new();
                    for c in &t.comments {
                        let n = self.next_comment_id_after(&map);
                        map.push((c.id.clone(), n));
                    }
                    let get = |old: &str| map.iter().find(|(a, _)| a == old).map(|(_, b)| b.clone());
                    let new_id = get(&t.id).unwrap_or_else(|| self.next_comment_id());
                    let comments = t
                        .comments
                        .iter()
                        .map(|c| Comment { id: get(&c.id).unwrap_or_default(), parent_id: c.parent_id.as_deref().and_then(get), ..c.clone() })
                        .collect();
                    self.threads.push(Thread { id: new_id.clone(), comments });
                    rename.push((id, new_id));
                }
                Some(t) => {
                    self.threads.push(t.clone());
                    keep.push(id);
                }
                None if self.threads.iter().any(|x| x.id == id) => keep.push(id),
                None => {}
            }
        }
        for p in paras.iter_mut() {
            for r in &mut p.runs {
                r.marks.comments = r
                    .marks
                    .comments
                    .iter()
                    .filter_map(|c| match rename.iter().find(|(a, _)| a == c) {
                        Some((_, n)) => Some(n.clone()),
                        None => keep.contains(c).then(|| c.clone()),
                    })
                    .collect();
            }
            p.normalize();
        }
    }

    /// The next free comment id, also skipping ids handed out in `taken`.
    fn next_comment_id_after(&self, taken: &[(String, String)]) -> String {
        let base: u64 = self.next_comment_id().parse().unwrap_or(1);
        let max_taken = taken.iter().filter_map(|(_, n)| n.parse::<u64>().ok()).max().map_or(0, |m| m + 1);
        base.max(max_taken).to_string()
    }

    /// Next free numeric comment id (Word wants integers).
    pub fn next_comment_id(&self) -> String {
        let max = self
            .threads
            .iter()
            .flat_map(|t| t.comments.iter())
            .filter_map(|c| c.id.parse::<u64>().ok())
            .max()
            .unwrap_or(0);
        (max + 1).to_string()
    }

    pub fn plain_text(&self) -> String {
        let mut s = String::new();
        for (i, p) in self.paras.iter().enumerate() {
            if i > 0 {
                s.push('\n');
            }
            if p.kind == Kind::Raw {
                s.push_str(&p.raw_label);
            } else {
                s.push_str(&p.text());
            }
        }
        s
    }
}
