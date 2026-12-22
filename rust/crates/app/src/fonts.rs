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
/// The interface font at CSS weight 700 (`UI_BOLD` is 600).
pub const UI_HEAVY: &str = "cm-ui-heavy";

/// The interface font at weight 500, and with every digit as wide as a 0
/// (`font-variant-numeric: tabular-nums`).
pub const UI_MEDIUM: &str = "cm-ui-medium";
pub const UI_DIGITS: &str = "cm-ui-digits";
/// What Chromium draws a `<button>` in that names no font: Arial.
pub const BUTTON: &str = "cm-button";
pub const BUTTON_BOLD: &str = "cm-button-bold";
/// The interface font's italic, at weights 400 and 700.
pub const UI_ITALIC: &str = "cm-ui-italic";
pub const UI_HEAVY_ITALIC: &str = "cm-ui-heavy-italic";

/// macOS' system font, which Chromium draws the desktop app's interface in
/// (`-apple-system`): a variable font, spaced by size as its `trak` table
/// says (2048ths of an em; the sizes past 28 aren't used here).
#[cfg(target_os = "macos")]
fn apple_ui(defs: &mut FontDefinitions) -> bool {
    use eframe::epaint::text::VariableFont;
    const TRACKING: [(f32, f32); 15] = [(6.0, 82.0), (9.0, 38.0), (10.0, 24.0), (11.0, 12.0), (12.0, 0.0), (13.0, -12.0), (14.0, -22.0), (15.0, -32.0), (16.0, -40.0), (17.0, -52.0), (20.0, -46.0), (22.0, -24.0), (24.0, 6.0), (28.0, 28.0), (32.0, 26.0)];
    let mut add = |file: &str, faces: &[(&str, f32)], tracked: bool| {
        // Kept for the life of the app: every size shares the one copy.
        let Ok(bytes) = std::fs::read(format!("/System/Library/Fonts/{file}")) else { return false };
        let bytes: &'static [u8] = Box::leak(bytes.into_boxed_slice());
        for (name, weight) in faces {
            let tracking = if tracked { TRACKING.iter().map(|(s, t)| (*s, t / 2048.0)).collect() } else { Vec::new() };
            let mut fd = FontData::from_static(bytes);
            fd.variable = Some(VariableFont { weight: *weight, tracking, even_digits: *name == UI_DIGITS });
            defs.font_data.insert(name.to_string(), Arc::new(fd));
        }
        true
    };
    let found = add("SFNS.ttf", &[(UI, 400.0), (UI_MEDIUM, 500.0), (UI_DIGITS, 400.0), (UI_BOLD, 600.0), (UI_HEAVY, 700.0)], true) && add("SFNSItalic.ttf", &[(UI_ITALIC, 400.0), (UI_HEAVY_ITALIC, 700.0)], true);
    if add("SFNSMono.ttf", &[("cm-ui-mono", 400.0)], false) {
        defs.families.entry(FontFamily::Monospace).or_default().insert(0, "cm-ui-mono".into());
    }
    found
}

#[cfg(not(target_os = "macos"))]
fn apple_ui(_: &mut FontDefinitions) -> bool {
    false
}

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

/// The fonts the desktop bundles (`src/editor/fonts`, Latin subsets), as
/// zlib-compressed TrueType. Licenses in `assets/fonts/LICENSES.md`.
static BUNDLED_FILES: &[(&str, &[u8])] = &[
    ("arimo-400-italic", include_bytes!("../assets/fonts/arimo-400-italic.ttf.z")),
    ("arimo-400", include_bytes!("../assets/fonts/arimo-400.ttf.z")),
    ("arimo-700-italic", include_bytes!("../assets/fonts/arimo-700-italic.ttf.z")),
    ("arimo-700", include_bytes!("../assets/fonts/arimo-700.ttf.z")),
    ("atkinson-hyperlegible-400", include_bytes!("../assets/fonts/atkinson-hyperlegible-400.ttf.z")),
    ("atkinson-hyperlegible-700", include_bytes!("../assets/fonts/atkinson-hyperlegible-700.ttf.z")),
    ("caladea-400-italic", include_bytes!("../assets/fonts/caladea-400-italic.ttf.z")),
    ("caladea-400", include_bytes!("../assets/fonts/caladea-400.ttf.z")),
    ("caladea-700-italic", include_bytes!("../assets/fonts/caladea-700-italic.ttf.z")),
    ("caladea-700", include_bytes!("../assets/fonts/caladea-700.ttf.z")),
    ("carlito-400-italic", include_bytes!("../assets/fonts/carlito-400-italic.ttf.z")),
    ("carlito-400", include_bytes!("../assets/fonts/carlito-400.ttf.z")),
    ("carlito-700-italic", include_bytes!("../assets/fonts/carlito-700-italic.ttf.z")),
    ("carlito-700", include_bytes!("../assets/fonts/carlito-700.ttf.z")),
    ("comic-neue-400-italic", include_bytes!("../assets/fonts/comic-neue-400-italic.ttf.z")),
    ("comic-neue-400", include_bytes!("../assets/fonts/comic-neue-400.ttf.z")),
    ("comic-neue-700-italic", include_bytes!("../assets/fonts/comic-neue-700-italic.ttf.z")),
    ("comic-neue-700", include_bytes!("../assets/fonts/comic-neue-700.ttf.z")),
    ("dejavu-sans-400-italic", include_bytes!("../assets/fonts/dejavu-sans-400-italic.ttf.z")),
    ("dejavu-sans-400", include_bytes!("../assets/fonts/dejavu-sans-400.ttf.z")),
    ("dejavu-sans-700-italic", include_bytes!("../assets/fonts/dejavu-sans-700-italic.ttf.z")),
    ("dejavu-sans-700", include_bytes!("../assets/fonts/dejavu-sans-700.ttf.z")),
    ("dejavu-serif-400-italic", include_bytes!("../assets/fonts/dejavu-serif-400-italic.ttf.z")),
    ("dejavu-serif-400", include_bytes!("../assets/fonts/dejavu-serif-400.ttf.z")),
    ("dejavu-serif-700-italic", include_bytes!("../assets/fonts/dejavu-serif-700-italic.ttf.z")),
    ("dejavu-serif-700", include_bytes!("../assets/fonts/dejavu-serif-700.ttf.z")),
    ("gelasio-400-italic", include_bytes!("../assets/fonts/gelasio-400-italic.ttf.z")),
    ("gelasio-400", include_bytes!("../assets/fonts/gelasio-400.ttf.z")),
    ("gelasio-700-italic", include_bytes!("../assets/fonts/gelasio-700-italic.ttf.z")),
    ("gelasio-700", include_bytes!("../assets/fonts/gelasio-700.ttf.z")),
    ("lexend-400", include_bytes!("../assets/fonts/lexend-400.ttf.z")),
    ("lexend-700", include_bytes!("../assets/fonts/lexend-700.ttf.z")),
    ("liberation-sans-narrow-400-italic", include_bytes!("../assets/fonts/liberation-sans-narrow-400-italic.ttf.z")),
    ("liberation-sans-narrow-400", include_bytes!("../assets/fonts/liberation-sans-narrow-400.ttf.z")),
    ("liberation-sans-narrow-700-italic", include_bytes!("../assets/fonts/liberation-sans-narrow-700-italic.ttf.z")),
    ("liberation-sans-narrow-700", include_bytes!("../assets/fonts/liberation-sans-narrow-700.ttf.z")),
    ("noto-sans-400-italic", include_bytes!("../assets/fonts/noto-sans-400-italic.ttf.z")),
    ("noto-sans-400", include_bytes!("../assets/fonts/noto-sans-400.ttf.z")),
    ("noto-sans-700-italic", include_bytes!("../assets/fonts/noto-sans-700-italic.ttf.z")),
    ("noto-sans-700", include_bytes!("../assets/fonts/noto-sans-700.ttf.z")),
    ("noto-serif-400-italic", include_bytes!("../assets/fonts/noto-serif-400-italic.ttf.z")),
    ("noto-serif-400", include_bytes!("../assets/fonts/noto-serif-400.ttf.z")),
    ("noto-serif-700-italic", include_bytes!("../assets/fonts/noto-serif-700-italic.ttf.z")),
    ("noto-serif-700", include_bytes!("../assets/fonts/noto-serif-700.ttf.z")),
    ("opendyslexic-400", include_bytes!("../assets/fonts/opendyslexic-400.ttf.z")),
    ("opendyslexic-700", include_bytes!("../assets/fonts/opendyslexic-700.ttf.z")),
    ("tinos-400-italic", include_bytes!("../assets/fonts/tinos-400-italic.ttf.z")),
    ("tinos-400", include_bytes!("../assets/fonts/tinos-400.ttf.z")),
    ("tinos-700-italic", include_bytes!("../assets/fonts/tinos-700-italic.ttf.z")),
    ("tinos-700", include_bytes!("../assets/fonts/tinos-700.ttf.z")),
];

/// The bundled file for a family name: the font itself, or its
/// metric-compatible stand-in (the desktop's `@font-face` rules, which try
/// the installed font first).
pub fn bundled_stem(family: &str) -> Option<&'static str> {
    Some(match family.trim().to_lowercase().as_str() {
        "calibri" | "carlito" => "carlito",
        "cambria" | "caladea" => "caladea",
        "times new roman" | "liberation serif" | "tinos" | "serif" => "tinos",
        "arial" | "helvetica" | "liberation sans" | "arimo" | "sans-serif" => "arimo",
        "arial narrow" | "liberation sans narrow" => "liberation-sans-narrow",
        "georgia" | "gelasio" => "gelasio",
        "comic sans ms" | "comic neue" => "comic-neue",
        "verdana" | "tahoma" | "dejavu sans" => "dejavu-sans",
        "dejavu serif" => "dejavu-serif",
        "noto sans" => "noto-sans",
        "noto serif" => "noto-serif",
        "atkinson hyperlegible" => "atkinson-hyperlegible",
        "lexend" => "lexend",
        "opendyslexic" => "opendyslexic",
        _ => return None,
    })
}

fn bundled_face(stem: &str, bold: bool, italic: bool) -> Option<Vec<u8>> {
    let want = format!("{stem}-{}{}", if bold { 700 } else { 400 }, if italic { "-italic" } else { "" });
    let z = BUNDLED_FILES.iter().find(|(n, _)| *n == want)?.1;
    let mut out = Vec::new();
    std::io::Read::read_to_end(&mut flate2::read::ZlibDecoder::new(z), &mut out).ok()?;
    Some(out)
}

/// The body-font picker's groups (`FONT_GROUPS`).
pub const FONT_GROUPS: &[(&str, &[&str])] = &[
    ("Recommended for readability", &["Atkinson Hyperlegible", "Lexend", "OpenDyslexic", "Verdana", "Tahoma", "Comic Sans MS"]),
    ("Microsoft Office defaults", &["Calibri", "Cambria", "Times New Roman", "Arial", "Arial Narrow", "Georgia"]),
    ("Apple defaults", &["Helvetica"]),
    ("Open-source / cross-platform", &["Liberation Serif", "Liberation Sans", "DejaVu Serif", "DejaVu Sans", "Noto Serif", "Noto Sans"]),
    ("Generic", &["serif", "sans-serif", "monospace"]),
];

/// Installed font families, looked up once.
fn system_families() -> &'static std::collections::HashSet<String> {
    static S: std::sync::OnceLock<std::collections::HashSet<String>> = std::sync::OnceLock::new();
    S.get_or_init(|| {
        let mut db = fontdb::Database::new();
        db.load_system_fonts();
        db.faces().flat_map(|f| f.families.iter().map(|(n, _)| n.to_lowercase())).collect()
    })
}

/// Whether the picker can offer `font` (`isFontAvailable`): bundled,
/// generic, or installed.
pub fn is_available(font: &str) -> bool {
    bundled_stem(font).is_some() || font == "monospace" || system_families().contains(&font.to_lowercase())
}

fn metrics(data: &[u8], index: u32) -> Option<(f32, f32)> {
    let f = ttf_parser::Face::parse(data, index).ok()?;
    let em = f.units_per_em() as f32;
    Some((f.ascender() as f32 / em, -f.descender() as f32 / em))
}

/// A font laid out as the browser does, at exact sizes and with its kerning.
/// Its bytes are kept for the life of the app.
fn exact(data: Vec<u8>, index: u32) -> FontData {
    let mut fd = FontData::from_static(Box::leak(data.into_boxed_slice()));
    fd.index = index;
    fd.variable = Some(eframe::epaint::text::VariableFont::default());
    fd
}

/// The document font's ascent and descent, in ems.
static DOC_METRICS: std::sync::Mutex<(f32, f32)> = std::sync::Mutex::new((0.891, 0.216));

/// How far down a line of `line_height` its baseline is for document text of
/// `size`, by CSS' rule (see `css_baseline` in vendor/epaint).
pub fn doc_baseline(size: f32, line_height: f32) -> f32 {
    let (a, d) = DOC_METRICS.lock().map_or((0.891, 0.216), |m| *m);
    let (up, down) = ((a * size).round(), (d * size).round());
    ((line_height - up - down) / 2.0).floor() + up
}

pub struct Loaded {
    pub defs: FontDefinitions,
    /// The family actually found, for the status bar / settings.
    pub family: Option<String>,
}

pub fn load(preferred: Option<&str>, ui_font: Option<&str>) -> Loaded {
    let mut defs = FontDefinitions::default();
    let mut db = fontdb::Database::new();
    db.load_system_fonts();
    color_emoji(&mut defs);

    let mut order: Vec<&str> = Vec::new();
    if let Some(p) = preferred {
        order.push(p);
    }
    order.extend(CANDIDATES);

    let mut found_family = None;
    for fam in order {
        let fam = if fam == "monospace" { if cfg!(target_os = "macos") { "Menlo" } else { "DejaVu Sans Mono" } } else { fam };
        let face = |weight: fontdb::Weight, style: fontdb::Style| {
            let q = fontdb::Query { families: &[fontdb::Family::Name(fam)], weight, style, ..Default::default() };
            let id = db.query(&q)?;
            db.with_face_data(id, |data, index| (data.to_vec(), index))
        };
        // The installed font first, then the bundled one (the desktop's
        // `local()` then `url()`); a generic name maps to its family.
        let installed = face(fontdb::Weight::NORMAL, fontdb::Style::Normal).filter(|_| !matches!(fam, "serif" | "sans-serif"));
        let (regular, bold, italic, bold_italic) = match installed {
            Some(regular) => {
                let bold = face(fontdb::Weight::BOLD, fontdb::Style::Normal).unwrap_or_else(|| regular.clone());
                let italic = face(fontdb::Weight::NORMAL, fontdb::Style::Italic).unwrap_or_else(|| regular.clone());
                let bold_italic = face(fontdb::Weight::BOLD, fontdb::Style::Italic).unwrap_or_else(|| bold.clone());
                (regular, bold, italic, bold_italic)
            }
            None => {
                let Some(stem) = bundled_stem(fam) else { continue };
                let Some(r) = bundled_face(stem, false, false) else { continue };
                let b = bundled_face(stem, true, false).unwrap_or_else(|| r.clone());
                let i = bundled_face(stem, false, true).unwrap_or_else(|| r.clone());
                let bi = bundled_face(stem, true, true).unwrap_or_else(|| b.clone());
                ((r, 0), (b, 0), (i, 0), (bi, 0))
            }
        };
        if let (Some(m), Ok(mut to)) = (metrics(&regular.0, regular.1), DOC_METRICS.lock()) {
            *to = m;
        }
        for (name, (data, index)) in [(REGULAR, regular), (BOLD, bold), (ITALIC, italic), (BOLD_ITALIC, bold_italic)] {
            let fd = exact(data, index);
            defs.font_data.insert(name.to_string(), Arc::new(fd));
        }
        found_family = Some(fam.to_string());
        break;
    }

    // The interface font: egui's proportional family leads with it, so every
    // label, button and menu uses it; its bold face backs `chrome::bold`.
    // `uiFont`: a family chosen in Settings, else the system's.
    let mut ui_found = ui_font.is_some_and(|f| !f.trim().is_empty() && ui_family(&mut defs, &db, f.trim()));
    if !ui_found {
        ui_found = apple_ui(&mut defs);
    }
    for fam in UI_CANDIDATES.iter().filter(|_| !ui_found).copied().collect::<Vec<_>>() {
        let face_of = |weight: fontdb::Weight, style: fontdb::Style| {
            let q = fontdb::Query { families: &[fontdb::Family::Name(fam)], weight, style, ..Default::default() };
            let id = db.query(&q)?;
            // A query falls back to any family; only take the one asked for.
            let named = db.face(id).is_some_and(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(fam)));
            if !named {
                return None;
            }
            db.with_face_data(id, |data, index| (data.to_vec(), index))
        };
        let face = |weight: fontdb::Weight| face_of(weight, fontdb::Style::Normal);
        let Some(regular) = face(fontdb::Weight::NORMAL) else { continue };
        let bold = face(fontdb::Weight::SEMIBOLD).or_else(|| face(fontdb::Weight::BOLD)).unwrap_or_else(|| regular.clone());
        let medium = face(fontdb::Weight::MEDIUM).unwrap_or_else(|| regular.clone());
        let heavy = face(fontdb::Weight::BOLD).unwrap_or_else(|| bold.clone());
        let italic = face_of(fontdb::Weight::NORMAL, fontdb::Style::Italic).unwrap_or_else(|| regular.clone());
        let heavy_italic = face_of(fontdb::Weight::BOLD, fontdb::Style::Italic).unwrap_or_else(|| heavy.clone());
        for (name, (data, index)) in [(UI_DIGITS, regular.clone()), (UI, regular), (UI_MEDIUM, medium), (UI_BOLD, bold), (UI_HEAVY, heavy), (UI_ITALIC, italic), (UI_HEAVY_ITALIC, heavy_italic)] {
            let fd = exact(data, index);
            defs.font_data.insert(name.to_string(), Arc::new(fd));
        }
        ui_found = true;
        break;
    }
    // Symbols the UI font lacks (\u{21b5}, \u{21e5}, \u{2298}), before egui's own fonts.
    for (i, name) in ["Lucida Grande", "Apple Symbols", "Segoe UI Symbol", "DejaVu Sans"].into_iter().enumerate() {
        let q = fontdb::Query { families: &[fontdb::Family::Name(name)], ..Default::default() };
        if let Some((data, index)) = db.query(&q).and_then(|id| db.with_face_data(id, |data, index| (data.to_vec(), index))) {
            let key = format!("cm-symbols-{i}");
            defs.font_data.insert(key.clone(), Arc::new(exact(data, index)));
            let list = defs.families.entry(FontFamily::Proportional).or_default();
            let at = list.iter().take_while(|n| n.starts_with("cm-symbols-")).count();
            list.insert(at, key);
        }
    }
    let base: Vec<String> = defs.families.get(&FontFamily::Proportional).cloned().unwrap_or_default();
    if ui_found {
        let mut prop = vec![UI.to_string()];
        prop.extend(base.iter().cloned());
        defs.families.insert(FontFamily::Proportional, prop);
    }
    for (name, weight, or) in [(BUTTON, fontdb::Weight::NORMAL, UI), (BUTTON_BOLD, fontdb::Weight::BOLD, UI_HEAVY)] {
        let q = fontdb::Query { families: &[fontdb::Family::Name("Arial"), fontdb::Family::Name("Liberation Sans")], weight, ..Default::default() };
        let found = db.query(&q).and_then(|id| db.with_face_data(id, |data, index| (data.to_vec(), index)));
        let mut list = vec![or.to_string()];
        if let Some((data, index)) = found {
            defs.font_data.insert(name.to_string(), Arc::new(exact(data, index)));
            list.insert(0, name.to_string());
        }
        list.retain(|n| defs.font_data.contains_key(n));
        list.extend(base.iter().cloned());
        defs.families.insert(FontFamily::Name(name.into()), list);
    }
    for name in [UI_MEDIUM, UI_DIGITS, UI_BOLD, UI_HEAVY, UI_ITALIC, UI_HEAVY_ITALIC] {
        let mut list = Vec::new();
        if ui_found {
            list.push(name.to_string());
        }
        list.extend(base.iter().cloned());
        defs.families.insert(FontFamily::Name(name.into()), list);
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

/// The system's color emoji font (Apple's, Segoe UI Emoji, Noto) ahead
/// of egui's one-color emoji, so emoji draw in color as in the Electron app.
/// Mapped, not read: Apple's file is about 180 MB and only the pages of the
/// emoji in use are touched.
fn color_emoji(defs: &mut FontDefinitions) {
    const PATHS: &[&str] = &[
        "/System/Library/Fonts/Apple Color Emoji.ttc",
        "/usr/share/fonts/truetype/noto/NotoColorEmoji.ttf",
        "/usr/share/fonts/noto/NotoColorEmoji.ttf",
        "/usr/share/fonts/google-noto-emoji/NotoColorEmoji.ttf",
        "/usr/share/fonts/noto-emoji/NotoColorEmoji.ttf",
        "/usr/share/fonts/TTF/NotoColorEmoji.ttf",
    ];
    static MAPPED: std::sync::OnceLock<Option<&'static [u8]>> = std::sync::OnceLock::new();
    let data = MAPPED.get_or_init(|| {
        let windows = std::env::var("WINDIR").ok().map(|w| format!("{w}\\Fonts\\seguiemj.ttf"));
        windows.iter().map(String::as_str).chain(PATHS.iter().copied()).find_map(|p| {
            let f = std::fs::File::open(p).ok()?;
            // SAFETY: a system font file, not written while the app runs.
            let map = unsafe { memmap2::Mmap::map(&f) }.ok()?;
            Some(&**Box::leak(Box::new(map)))
        })
    });
    let Some(data) = *data else { return };
    defs.font_data.insert("cm-color-emoji".into(), Arc::new(eframe::egui::FontData::from_static(data)));
    for fam in [FontFamily::Proportional, FontFamily::Monospace] {
        let list = defs.families.entry(fam).or_default();
        let at = list.iter().position(|n| n.contains("Emoji") || n.contains("emoji")).unwrap_or(list.len());
        list.insert(at, "cm-color-emoji".into());
    }
}

/// Load `fam` as the interface font (installed, else bundled); false if
/// neither has it.
fn ui_family(defs: &mut FontDefinitions, db: &fontdb::Database, fam: &str) -> bool {
    let face_of = |weight: fontdb::Weight, style: fontdb::Style| {
        let q = fontdb::Query { families: &[fontdb::Family::Name(fam)], weight, style, ..Default::default() };
        let id = db.query(&q)?;
        let named = db.face(id).is_some_and(|f| f.families.iter().any(|(n, _)| n.eq_ignore_ascii_case(fam)));
        if !named {
            return None;
        }
        db.with_face_data(id, |data, index| (data.to_vec(), index))
    };
    let faces = match face_of(fontdb::Weight::NORMAL, fontdb::Style::Normal) {
        Some(regular) => {
            let face = |w| face_of(w, fontdb::Style::Normal);
            let bold = face(fontdb::Weight::SEMIBOLD).or_else(|| face(fontdb::Weight::BOLD)).unwrap_or_else(|| regular.clone());
            let medium = face(fontdb::Weight::MEDIUM).unwrap_or_else(|| regular.clone());
            let heavy = face(fontdb::Weight::BOLD).unwrap_or_else(|| bold.clone());
            let italic = face_of(fontdb::Weight::NORMAL, fontdb::Style::Italic).unwrap_or_else(|| regular.clone());
            let heavy_italic = face_of(fontdb::Weight::BOLD, fontdb::Style::Italic).unwrap_or_else(|| heavy.clone());
            [regular.clone(), regular, medium, bold, heavy, italic, heavy_italic]
        }
        None => {
            let Some(stem) = bundled_stem(fam) else { return false };
            let Some(r) = bundled_face(stem, false, false) else { return false };
            let b = bundled_face(stem, true, false).unwrap_or_else(|| r.clone());
            let i = bundled_face(stem, false, true).unwrap_or_else(|| r.clone());
            let bi = bundled_face(stem, true, true).unwrap_or_else(|| b.clone());
            [(r.clone(), 0), (r.clone(), 0), (r, 0), (b.clone(), 0), (b, 0), (i, 0), (bi, 0)]
        }
    };
    for (name, (data, index)) in [UI_DIGITS, UI, UI_MEDIUM, UI_BOLD, UI_HEAVY, UI_ITALIC, UI_HEAVY_ITALIC].into_iter().zip(faces) {
        defs.font_data.insert(name.to_string(), Arc::new(exact(data, index)));
    }
    true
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

#[cfg(all(test, target_os = "macos"))]
mod tests {
    use super::*;

    /// Line widths Chrome gives the same text (measured 2026-12-12).
    #[test]
    fn text_is_as_wide_as_the_browsers() {
        use eframe::egui::{Color32, Context, FontId};
        let ctx = Context::default();
        ctx.set_fonts(load(None, None).defs);
        ctx.set_pixels_per_point(2.0);
        let _ = ctx.run(Default::default(), |_| {});
        let w = |t: &str, f: FontId| ctx.fonts(|x| x.layout_no_wrap(t.into(), f, Color32::BLACK));
        for (text, font, chrome) in [
            ("Emissions are rising", FontId::proportional(13.0), 119.875),
            ("Reader 1: 0:20", FontId::proportional(13.0), 87.547),
            ("Reader 1: 0:20", FontId::proportional(12.8), 86.422),
            ("CardMirror is an editor for debate", FontId::new(14.6667, family(false, false)), 199.0625),
        ] {
            let g = w(text, font);
            let got = g.size().x;
            eprintln!("{text}: {got} vs {chrome}: {:?}", g.rows[0].glyphs.iter().map(|g| (g.chr, (g.advance_width * 1000.0).round() / 1000.0, (g.pos.x * 100.0).round() / 100.0)).collect::<Vec<_>>());
            assert!((got - chrome).abs() < 0.3, "{text}: {got} vs {chrome}");
        }
        let doc = || family(false, false);
        for (f, size, lh, base) in [(FontFamily::Proportional, 13.0, 16.9, 13.0), (FontFamily::Proportional, 12.48, 12.48, 10.0), (doc(), 14.6667, 19.067, 14.0), (doc(), 29.3333, 35.2, 27.0), (doc(), 34.6667, 41.6, 32.0), (doc(), 10.6667, 13.867, 10.0)] {
            let mut j = eframe::egui::text::LayoutJob::default();
            j.append("Emx", 0.0, eframe::egui::TextFormat { font_id: FontId::new(size, f.clone()), line_height: Some(lh), ..Default::default() });
            assert_eq!(ctx.fonts(|x| x.layout_job(j)).rows[0].glyphs[0].pos.y, base, "{f:?} {size}");
            if f != FontFamily::Proportional {
                assert_eq!(doc_baseline(size, lh), base);
            }
        }
    }
}

/// Emoji joined from several characters and drawn from colored outlines (the
/// kind Windows has), with two small fonts made for this.
#[cfg(test)]
mod color_outline_tests {
    use eframe::egui::{Color32, Context, FontData, FontDefinitions, FontFamily, FontId};
    use std::sync::Arc;

    /// Each character's advance, and the color in the middle of each quarter
    /// of the first one, left to right.
    fn draw(font: &'static [u8], text: &str) -> (Vec<f32>, [[u8; 3]; 4]) {
        let mut defs = FontDefinitions::empty();
        defs.font_data.insert("cm-color-emoji".into(), Arc::new(FontData::from_static(font)));
        for f in [FontFamily::Proportional, FontFamily::Monospace] {
            defs.families.insert(f, vec!["cm-color-emoji".into()]);
        }
        let ctx = Context::default();
        ctx.set_fonts(defs);
        let _ = ctx.run(Default::default(), |_| {});
        let g = ctx.fonts(|f| f.layout_no_wrap(text.into(), FontId::proportional(40.0), Color32::BLACK));
        let glyphs = &g.rows[0].glyphs;
        let uv = glyphs[0].uv_rect;
        assert!(uv.color, "{text} isn't in color");
        let img = ctx.fonts(|f| f.image());
        let mid = |q: usize| {
            let x = uv.min[0] as usize + (uv.max[0] - uv.min[0]) as usize * (2 * q + 1) / 8;
            let c = img[(x, (uv.min[1] + uv.max[1]) as usize / 2)];
            [c.r(), c.g(), c.b()]
        };
        (glyphs.iter().map(|g| g.advance_width).collect(), [0, 1, 2, 3].map(mid))
    }

    const RED: [u8; 3] = [255, 0, 0];
    const BLUE: [u8; 3] = [0, 0, 255];
    const GREEN: [u8; 3] = [0, 255, 0];

    #[test]
    fn flat_layers() {
        let font = include_bytes!("../assets/test-fonts/colr0.ttf");
        assert_eq!(draw(font, "\u{1F600}").1, [BLUE, BLUE, RED, RED]);
        let (w, c) = draw(font, "\u{1F44D}\u{1F3FD}");
        assert_eq!((w[1], c), (0.0, [GREEN; 4]));
        // Apart, they are two emoji.
        assert!(draw(font, "\u{1F44D}\u{1F600}").0[1] > 30.0);
    }

    #[test]
    fn gradients_and_blends() {
        let font = include_bytes!("../assets/test-fonts/colr1.ttf");
        let line = draw(font, "\u{1F600}").1;
        for (q, t) in line.iter().zip([0.125, 0.375, 0.625, 0.875]) {
            assert!((q[0] as f32 - 255.0 * (1.0 - t)).abs() < 8.0 && (q[2] as f32 - 255.0 * t).abs() < 8.0, "{line:?}");
        }
        // A green disc of radius 200 in red; then blue only inside a right half.
        assert_eq!(draw(font, "\u{1F44D}").1, [RED, GREEN, GREEN, RED]);
        assert_eq!(draw(font, "\u{1F44D}\u{1F3FD}").1, [BLUE; 4]);
    }
}
