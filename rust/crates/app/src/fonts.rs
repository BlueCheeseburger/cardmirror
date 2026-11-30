//! System fonts. egui's built-in fonts have no bold or italic faces, and
//! debate docs need both, so the four faces of the display font are loaded
//! from the OS. Calibri is Verbatim's default; Carlito is its
//! metric-compatible stand-in on Linux.

use eframe::egui::{FontData, FontDefinitions, FontFamily};
use std::sync::Arc;

pub const REGULAR: &str = "cm-regular";
pub const BOLD: &str = "cm-bold";
pub const ITALIC: &str = "cm-italic";
pub const BOLD_ITALIC: &str = "cm-bold-italic";

const CANDIDATES: &[&str] = &[
    "Calibri",
    "Carlito",
    "Segoe UI",
    "Helvetica Neue",
    "Arial",
    "Liberation Sans",
    "DejaVu Sans",
    "Noto Sans",
    "FreeSans",
];

pub struct Loaded {
    pub defs: FontDefinitions,
    /// The family actually found, for the status bar / settings.
    pub family: Option<String>,
}

pub fn load(preferred: Option<&str>) -> Loaded {
    let mut defs = FontDefinitions::default();
    let mut db = fontdb::Database::new();
    db.load_system_fonts();

    let mut order: Vec<&str> = Vec::new();
    if let Some(p) = preferred {
        order.push(p);
    }
    order.extend(CANDIDATES);

    let mut found_family = None;
    for fam in order {
        let face = |weight: fontdb::Weight, style: fontdb::Style| {
            let q = fontdb::Query { families: &[fontdb::Family::Name(fam)], weight, style, ..Default::default() };
            let id = db.query(&q)?;
            db.with_face_data(id, |data, index| (data.to_vec(), index))
        };
        let Some(regular) = face(fontdb::Weight::NORMAL, fontdb::Style::Normal) else { continue };
        let bold = face(fontdb::Weight::BOLD, fontdb::Style::Normal).unwrap_or_else(|| regular.clone());
        let italic = face(fontdb::Weight::NORMAL, fontdb::Style::Italic).unwrap_or_else(|| regular.clone());
        let bold_italic = face(fontdb::Weight::BOLD, fontdb::Style::Italic).unwrap_or_else(|| bold.clone());
        for (name, (data, index)) in [(REGULAR, regular), (BOLD, bold), (ITALIC, italic), (BOLD_ITALIC, bold_italic)] {
            let mut fd = FontData::from_owned(data);
            fd.index = index;
            defs.font_data.insert(name.to_string(), Arc::new(fd));
        }
        found_family = Some(fam.to_string());
        break;
    }

    // Each face falls back to egui's defaults for glyphs it lacks (emoji,
    // symbols), and if no system font was found at all, egui's default
    // proportional font stands in for every face.
    let fallback: Vec<String> = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    for name in [REGULAR, BOLD, ITALIC, BOLD_ITALIC] {
        let mut list = Vec::new();
        if found_family.is_some() {
            list.push(name.to_string());
        }
        list.extend(fallback.iter().cloned());
        defs.families.insert(FontFamily::Name(name.into()), list);
    }
    Loaded { defs, family: found_family }
}

pub fn family(bold: bool, italic: bool) -> FontFamily {
    FontFamily::Name(
        match (bold, italic) {
            (false, false) => REGULAR,
            (true, false) => BOLD,
            (false, true) => ITALIC,
            (true, true) => BOLD_ITALIC,
        }
        .into(),
    )
}
