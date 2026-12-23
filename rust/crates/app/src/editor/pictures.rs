//! Pictures in the page (`image-resize-nodeview.ts`, `image-drop-plugin.ts`,
//! the image half of `paste-plugin.ts`): clicking one selects it, with
//! handles to resize it and a toolbar under it; dragging one moves it.
//!
//! A selected picture is an ordinary selection of its one character, so
//! Delete, copy, cut and typing over it need nothing of their own.

use super::*;
use crate::chrome;

/// The page's text column at 96 dpi: 6.5 inches (`TEXT_COLUMN_PX`).
const COLUMN: f32 = 624.0;
/// No side is dragged smaller than this.
const MIN: f32 = 16.0;

/// A handle's place: -1, 0 or 1 across and down.
type Dir = (i8, i8);
const HANDLES: [Dir; 8] = [(-1, -1), (0, -1), (1, -1), (1, 0), (1, 1), (0, 1), (-1, 1), (-1, 0)];

/// A handle being dragged.
pub(super) struct Resizing {
    dir: Dir,
    from: Pos2,
    size: Vec2,
    changed: bool,
}

/// A width and height no wider than the page, as a paste gives it.
pub fn fit(w: f32, h: f32) -> Vec2 {
    if w <= COLUMN { Vec2::new(w, h) } else { Vec2::new(COLUMN, (h * COLUMN / w).round()) }
}

/// The size a drag of `d` (CSS px) on a handle gives: the picture keeps its
/// shape; the top and bottom handles follow the vertical, the rest the horizontal.
fn resized(dir: Dir, start: Vec2, d: Vec2) -> Vec2 {
    let aspect = start.x / start.y;
    let w = match dir {
        (0, y) => (start.y + d.y * y as f32) * aspect,
        (x, _) => start.x + d.x * x as f32,
    };
    let w = w.max(if aspect >= 1.0 { MIN * aspect } else { MIN });
    Vec2::new(w, w / aspect)
}

/// A picture's own size in pixels, from its header.
pub fn natural(data: &[u8]) -> Option<Vec2> {
    let r = image::ImageReader::new(std::io::Cursor::new(data)).with_guessed_format().ok()?;
    let (w, h) = r.into_dimensions().ok()?;
    (w > 0 && h > 0).then(|| Vec2::new(w as f32, h as f32))
}

fn emu(px: f32) -> u64 {
    (px.round().max(1.0) as f64 * cardmirror_core::Image::EMU_PER_PX) as u64
}

/// A picture from a file's bytes, shrunk to the page if it is wider.
pub fn from_bytes(data: Vec<u8>, content_type: &str) -> cardmirror_core::Image {
    let size = natural(&data).map(|s| fit(s.x, s.y));
    cardmirror_core::Image { data, content_type: content_type.into(), width_emu: size.map_or(0, |s| emu(s.x)), height_emu: size.map_or(0, |s| emu(s.y)), alt: String::new() }
}

impl Editor {
    /// The picture that is the whole selection.
    pub fn picked(&self) -> Option<Pos> {
        let (a, b) = (self.sel.from(), self.sel.to());
        (a.para == b.para && a.offset + 1 == b.offset && self.image_at(a).is_some()).then_some(a)
    }

    pub(super) fn pick(&mut self, at: Pos) {
        self.sel = Selection { anchor: at, head: Pos::new(at.para, at.offset + 1) };
        self.typing_marks = None;
        self.goal_x = None;
    }

    /// The picture drawn under a point on the screen, last frame.
    pub(super) fn picture_under(&self, at: Pos2) -> Option<Pos> {
        self.pics.iter().find(|(_, r)| r.contains(at)).map(|(p, _)| *p).filter(|p| self.image_at(*p).is_some())
    }

    /// Change a picture in place. Its texture carries over while its bytes do.
    fn edit_image(&mut self, at: Pos, change: impl FnOnce(&mut cardmirror_core::Image)) {
        let Some(old) = self.image_at(at) else { return };
        let mut new = (*old).clone();
        change(&mut new);
        let same = new.data == old.data;
        let new = Arc::new(new);
        if let (true, Some((_, tex))) = (same, self.textures.get(&(Arc::as_ptr(&old) as usize)).cloned()) {
            self.textures.insert(Arc::as_ptr(&new) as usize, (new.clone(), tex));
        }
        let mut k = 0;
        let para = &mut self.doc.paras[at.para];
        for r in &mut para.runs {
            if k == at.offset {
                r.image = Some(new);
                break;
            }
            k += r.text.chars().count();
        }
        para.touch();
    }

    fn size_image(&mut self, at: Pos, size: Vec2) {
        self.edit_image(at, |im| (im.width_emu, im.height_emu) = (emu(size.x), emu(size.y)));
    }

    /// Another picture in this one's place, as wide. The alt text goes: it
    /// described the old one.
    pub fn replace_image(&mut self, at: Pos, mut new: cardmirror_core::Image) {
        if self.locked() || self.image_at(at).is_none() {
            return;
        }
        self.checkpoint(EditKind::Other);
        self.edit_image(at, |im| {
            if im.width_emu > 0 && new.width_emu > 0 {
                new.height_emu = (im.width_emu as f64 * new.height_emu as f64 / new.width_emu as f64) as u64;
                new.width_emu = im.width_emu;
            }
            *im = new;
        });
        self.pick(at);
    }

    /// Put pictures where they were dropped, the last one selected.
    pub fn insert_images_at(&mut self, at: Pos, images: Vec<cardmirror_core::Image>) {
        if self.locked() || images.is_empty() {
            return;
        }
        self.checkpoint(EditKind::Other);
        let runs = images.into_iter().map(|im| cardmirror_core::Run::image(im, Marks::default())).collect();
        let end = self.doc.insert_slice(self.doc.clamp(at), &[Para::new(Kind::Normal, runs)]);
        self.moved();
        self.pick(Pos::new(end.para, end.offset.saturating_sub(1)));
    }

    /// Paste the clipboard's picture, for a clipboard with no words on it (a
    /// screenshot). Word puts a picture beside its text; that one is left alone.
    pub(super) fn paste_picture(&mut self) -> bool {
        let Some(data) = crate::clip::picture() else { return false };
        self.insert_image(from_bytes(data, "image/png"));
        true
    }

    /// The selected picture's outline, handles and toolbar.
    pub(super) fn picture_tools(&mut self, ui: &mut Ui, display: &Display) {
        let Some(at) = self.picked().filter(|_| !self.locked()) else {
            self.resizing = None;
            return;
        };
        let Some(&(_, r)) = self.pics.iter().find(|(p, _)| *p == at) else { return };
        let t = chrome::tokens_ui(ui);
        let p = ui.painter_at(ui.clip_rect());
        p.rect_stroke(r.expand(2.0), 0.0, Stroke::new(2.0_f32, t.accent), egui::StrokeKind::Outside);
        for dir in HANDLES {
            let (x, y) = (dir.0 as f32, dir.1 as f32);
            let size = match dir {
                (0, _) => Vec2::new(16.0, 6.0),
                (_, 0) => Vec2::new(6.0, 16.0),
                _ => Vec2::splat(11.0),
            };
            let h = Rect::from_center_size(r.center() + r.size() * Vec2::new(x, y) / 2.0, size);
            p.rect(h, size.min_elem() / 2.0, egui::Color32::WHITE, Stroke::new(1.0_f32, egui::Color32::from_gray(0x9a)), egui::StrokeKind::Inside);
            let resp = ui.interact(h.expand(2.0).intersect(ui.clip_rect()), self.id.with(("pic-handle", dir)), Sense::drag()).on_hover_cursor(match dir {
                (0, _) => egui::CursorIcon::ResizeVertical,
                (_, 0) => egui::CursorIcon::ResizeHorizontal,
                (a, b) if a == b => egui::CursorIcon::ResizeNwSe,
                _ => egui::CursorIcon::ResizeNeSw,
            });
            if resp.drag_started() {
                let from = ui.input(|i| i.pointer.press_origin()).unwrap_or(h.center());
                self.resizing = Some(Resizing { dir, from, size: r.size() / display.zoom, changed: false });
            }
            if resp.dragged() {
                if let (Some(z), Some(ptr)) = (self.resizing.take().filter(|z| z.dir == dir), resp.interact_pointer_pos()) {
                    let size = resized(dir, z.size, (ptr - z.from) / display.zoom);
                    // No wider than it can be shown.
                    let size = size * ((self.wrap - 4.0) / display.zoom / size.x).min(1.0);
                    let changed = z.changed || (size - z.size).length() >= 1.0;
                    if changed {
                        if !z.changed {
                            self.checkpoint(EditKind::Other);
                        }
                        self.size_image(at, size);
                    }
                    self.resizing = Some(Resizing { changed, ..z });
                }
            }
            if resp.drag_stopped() {
                self.resizing = None;
            }
        }
        if self.resizing.is_none() && self.text_drag.is_none() {
            self.picture_bar(ui, at, r);
        }
    }

    /// `.pmd-image-toolbar`: sizes, alt text, replace, delete.
    fn picture_bar(&mut self, ui: &mut Ui, at: Pos, r: Rect) {
        let Some(im) = self.image_at(at) else { return };
        let t = chrome::tokens_ui(ui);
        let own = natural(&im.data);
        let (w, h) = im.size_px();
        let shape = own.map_or(h / w, |s| s.y / s.x);
        let near = |a: f32| (a - w).abs() <= 1.0;
        let scale = |pct: f32| own.map(|s| (s * pct / 100.0).round());
        // (label, tip, the size it sets, on, enabled); None starts a group.
        let mut items: Vec<Option<(String, String, Option<Vec2>, bool, bool)>> = Vec::new();
        for pct in [25.0, 50.0, 75.0, 100.0] {
            let s = scale(pct);
            let tip = s.map_or("This image\u{2019}s original size isn\u{2019}t known".into(), |s| format!("{pct}% of the image\u{2019}s original size ({} \u{d7} {} px)", s.x, s.y));
            let name = if pct == 100.0 { "Original size".into() } else { format!("{pct}%") };
            items.push(Some((name, tip, s, s.is_some_and(|s| near(s.x)), s.is_some())));
        }
        items.push(None);
        items.push(Some(("Fit width".into(), "As wide as the page (6.5 in)".into(), Some(Vec2::new(COLUMN, COLUMN * shape)), near(COLUMN), true)));
        items.push(None);
        for (name, tip) in [("Alt text", "Describe the image for screen readers"), ("Replace", "Swap in another image at this width"), ("Delete", "Remove the image")] {
            items.push(Some((name.into(), tip.into(), None, false, true)));
        }
        let galleys: Vec<_> = items.iter().map(|i| i.as_ref().map(|i| ui.painter().layout_no_wrap(i.0.clone(), egui::FontId::proportional(12.0), if i.3 { t.accent } else if i.4 { t.text } else { t.text_muted }))).collect();
        let widths: Vec<f32> = galleys.iter().map(|g| g.as_ref().map_or(5.0, |g| g.size().x + 16.0)).collect();
        let size = Vec2::new(8.0 + widths.iter().sum::<f32>() + 2.0 * (widths.len() - 1) as f32, 30.4);
        // Under the picture, or as low as the view shows.
        let clip = ui.clip_rect();
        if r.min.y > clip.max.y || r.max.y < clip.min.y {
            return;
        }
        let min = Pos2::new(r.min.x.min(clip.max.x - size.x - 4.0).max(clip.min.x + 4.0), (r.max.y + 8.0).min(clip.max.y - size.y - 6.0));
        let bar = Rect::from_min_size(min, size);
        // A click between the buttons isn't a click in the text.
        ui.interact(bar, self.id.with("pic-bar"), Sense::click_and_drag()).on_hover_cursor(egui::CursorIcon::Default);
        let p = ui.painter_at(clip);
        p.add(egui::Shadow { offset: [0, 2], blur: 10, spread: 0, color: egui::Color32::from_black_alpha(60) }.as_shape(bar, 6.0));
        p.rect(bar, 6.0, t.bg, Stroke::new(1.0_f32, t.border_soft), egui::StrokeKind::Inside);
        let mut x = bar.min.x + 4.0;
        for (k, item) in items.into_iter().enumerate() {
            let b = Rect::from_min_size(Pos2::new(x, bar.min.y + 4.0), Vec2::new(widths[k], 22.4));
            x += widths[k] + 2.0;
            let (Some((name, tip, set, on, enabled)), Some(g)) = (item, &galleys[k]) else {
                p.vline(b.center().x, (b.min.y + 2.0)..=(b.max.y - 2.0), Stroke::new(1.0_f32, t.border_soft));
                continue;
            };
            let resp = ui.interact(b, self.id.with(("pic-btn", k)), if enabled { Sense::click() } else { Sense::hover() });
            if on {
                p.rect_filled(b, 4.0, t.accent.gamma_multiply(0.14));
            } else if enabled && resp.hovered() {
                p.rect_filled(b, 4.0, t.hover);
            }
            p.galley(b.center() - g.size() / 2.0, g.clone(), t.text);
            let resp = resp.on_hover_cursor(if enabled { egui::CursorIcon::PointingHand } else { egui::CursorIcon::Default }).on_hover_text(tip);
            if !resp.clicked() {
                continue;
            }
            match (name.as_str(), set) {
                (_, Some(s)) if !on => {
                    self.checkpoint(EditKind::Other);
                    self.size_image(at, s);
                }
                ("Alt text", _) => self.image_request = Some((ImageAct::EditAlt, at)),
                ("Replace", _) => self.image_request = Some((ImageAct::Replace, at)),
                ("Delete", _) => {
                    self.checkpoint(EditKind::Other);
                    self.delete_selection();
                    self.request_focus = true;
                }
                _ => {}
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn png(w: u32, h: u32) -> Vec<u8> {
        let mut out = std::io::Cursor::new(Vec::new());
        image::DynamicImage::new_rgb8(w, h).write_to(&mut out, image::ImageFormat::Png).unwrap();
        out.into_inner()
    }

    #[test]
    fn a_drag_keeps_the_shape() {
        let s = Vec2::new(200.0, 100.0);
        assert_eq!(resized((1, 1), s, Vec2::new(100.0, 5.0)), Vec2::new(300.0, 150.0));
        assert_eq!(resized((-1, 0), s, Vec2::new(100.0, 0.0)), Vec2::new(100.0, 50.0));
        assert_eq!(resized((0, 1), s, Vec2::new(70.0, 50.0)), Vec2::new(300.0, 150.0));
        assert_eq!(resized((0, -1), s, Vec2::new(0.0, 500.0)), Vec2::new(32.0, 16.0));
    }

    #[test]
    fn a_wide_picture_is_shrunk_to_the_page() {
        let im = from_bytes(png(1248, 100), "image/png");
        assert_eq!(im.size_px(), (624.0, 50.0));
        assert_eq!(from_bytes(png(30, 20), "image/png").size_px(), (30.0, 20.0));
    }

    #[test]
    fn dropped_replaced_and_deleted() {
        let mut e = Editor::new(Doc::new(vec![Para::text_para(Kind::Normal, "abcd")]), Id::new("pic"));
        e.insert_images_at(Pos::new(0, 2), vec![from_bytes(png(40, 20), "image/png"), from_bytes(png(10, 10), "image/png")]);
        assert_eq!((e.doc.paras.len(), e.doc.paras[0].len()), (1, 6));
        assert_eq!(e.picked(), Some(Pos::new(0, 3)));
        // As wide as the one it replaces, in its own shape.
        e.replace_image(Pos::new(0, 2), from_bytes(png(20, 60), "image/png"));
        assert_eq!(e.image_at(Pos::new(0, 2)).unwrap().size_px(), (40.0, 120.0));
        e.undo();
        assert_eq!(e.image_at(Pos::new(0, 2)).unwrap().size_px(), (40.0, 20.0));
        e.undo();
        assert_eq!(e.doc.plain_text().trim(), "abcd");
    }
}
