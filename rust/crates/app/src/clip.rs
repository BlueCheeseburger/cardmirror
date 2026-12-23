//! Putting a copy on the system clipboard: plain text plus the HTML the
//! desktop writes (`cardmirror_core::clipboard_html`), so a paste into Word,
//! Google Docs or an email keeps the cards' look, and a paste into either
//! CardMirror keeps their structure.

use std::sync::Mutex;

use cardmirror_core::clipboard_html::{clipboard_html, Appearance};

use crate::display::Display;
use crate::editor::RichClipboard;

/// Held for the life of the app: on X11 the copy is served from this
/// process, and dropping the handle would drop the copy.
static BOARD: Mutex<Option<arboard::Clipboard>> = Mutex::new(None);

/// The frozen look, from the display settings the editor draws with.
pub fn appearance(d: &Display) -> Appearance {
    Appearance {
        normal: d.body_pt,
        pocket: d.pocket_pt,
        hat: d.hat_pt,
        block: d.block_pt,
        tag: d.tag_pt,
        analytic: d.analytic_pt,
        cite: d.cite_pt,
        underline: d.body_pt,
        emphasis: d.body_pt,
        body_font: d.font.clone().filter(|f| !f.trim().is_empty()).unwrap_or_else(|| "Times New Roman".into()),
        ..Appearance::default()
    }
}

/// Copy `c`: its HTML (a selection's, or built here for whole paragraphs)
/// with the text as the plain-text fallback. Falls back to text alone
/// through egui when the system clipboard can't be opened.
pub fn publish(ctx: &eframe::egui::Context, c: &RichClipboard, d: &Display) {
    if crate::testdrive::on() {
        return;
    }
    let html = c.html.clone().or_else(|| (!c.paras.is_empty()).then(|| clipboard_html(&c.paras, &c.threads, &appearance(d)))).filter(|h| !h.is_empty());
    if let Some(html) = html {
        let mut board = BOARD.lock().unwrap_or_else(|e| e.into_inner());
        if board.is_none() {
            *board = arboard::Clipboard::new().ok();
        }
        if let Some(b) = board.as_mut() {
            if b.set_html(&html, Some(&c.text)).is_ok() {
                return;
            }
        }
    }
    ctx.copy_text(c.text.clone());
}

/// The clipboard's picture, as a PNG.
pub fn picture() -> Option<Vec<u8>> {
    if crate::testdrive::on() {
        return crate::testdrive::take_picture();
    }
    let im = arboard::Clipboard::new().ok()?.get_image().ok()?;
    let rgba = image::RgbaImage::from_raw(im.width as u32, im.height as u32, im.bytes.into_owned())?;
    let mut out = std::io::Cursor::new(Vec::new());
    rgba.write_to(&mut out, image::ImageFormat::Png).ok()?;
    Some(out.into_inner())
}
