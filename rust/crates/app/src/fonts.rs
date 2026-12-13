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
/// The interface font (the desktop's system-UI stack) and its bold face.
pub const UI: &str = "cm-ui";
pub const UI_BOLD: &str = "cm-ui-bold";

/// The desktop's `--pmd-ui-font` stack, in order, with Linux stand-ins.
const UI_CANDIDATES: &[&str] = &[
    "Segoe UI",
    "SF Pro Text",
    "SF NS",
    "Roboto",
    "Helvetica Neue",
    "Inter",
    "Arial",
    "Liberation Sans",
    "Noto Sans",
    "DejaVu Sans",
];

/// The document font: the desktop's default body font is Times New Roman
/// (`bodyFont`); Liberation Serif and Tinos are its metric-compatible
/// stand-ins on Linux. Calibri (Verbatim's) and sans faces are fallbacks.
const CANDIDATES: &[&str] = &[
    "Times New Roman",
    "Liberation Serif",
    "Tinos",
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

    // The interface font: egui's proportional family leads with it, so every
    // label, button and menu uses it; its bold face backs `chrome::bold`.
    let mut ui_found = false;
    for fam in UI_CANDIDATES {
        let face = |weight: fontdb::Weight| {
            let q = fontdb::Query { families: &[fontdb::Family::Name(fam)], weight, style: fontdb::Style::Normal, ..Default::default() };
            let id = db.query(&q)?;
            // A query falls back to any family; only take the one asked for.
            let named = db.face(id).is_some_and(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(fam)));
            if !named {
                return None;
            }
            db.with_face_data(id, |data, index| (data.to_vec(), index))
        };
        let Some(regular) = face(fontdb::Weight::NORMAL) else { continue };
        let bold = face(fontdb::Weight::SEMIBOLD).or_else(|| face(fontdb::Weight::BOLD)).unwrap_or_else(|| regular.clone());
        for (name, (data, index)) in [(UI, regular), (UI_BOLD, bold)] {
            let mut fd = FontData::from_owned(data);
            fd.index = index;
            defs.font_data.insert(name.to_string(), Arc::new(fd));
        }
        ui_found = true;
        break;
    }
    let base: Vec<String> = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if ui_found {
        let mut prop = vec![UI.to_string()];
        prop.extend(base.iter().cloned());
        defs.families.insert(FontFamily::Proportional, prop);
    }
    let mut ui_bold = Vec::new();
    if ui_found {
        ui_bold.push(UI_BOLD.to_string());
    }
    ui_bold.extend(base.iter().cloned());
    defs.families.insert(FontFamily::Name(UI_BOLD.into()), ui_bold);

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
