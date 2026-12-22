//! CardMirror: emoji made of several characters (skin tones, flags, families,
//! keycaps), joined by the emoji font's own shaping tables, and emoji drawn as
//! colored outlines (`COLR`: Segoe UI Emoji, newer Noto Color Emoji).

use rustybuzz::ttf_parser::{self, GlyphId, OutlineBuilder, RgbaColor, colr};
use std::sync::Mutex;
use tiny_skia::{BlendMode, FillRule, Mask, Path, PathBuilder, Pixmap, PixmapPaint, PremultipliedColorU8, Rect, Transform};

/// The name of the system's color emoji font in `FontDefinitions`.
pub(crate) const FONT: &str = "cm-color-emoji";

/// The emoji font, parsed once.
pub(crate) fn face(bytes: &'static [u8], index: u32) -> Option<&'static rustybuzz::Face<'static>> {
    static FACES: Mutex<Vec<(usize, u32, &'static rustybuzz::Face<'static>)>> = Mutex::new(Vec::new());
    let (at, mut faces) = (bytes.as_ptr() as usize, FACES.lock().ok()?);
    if let Some(f) = faces.iter().find(|f| (f.0, f.1) == (at, index)) {
        return Some(f.2);
    }
    let f: &'static _ = Box::leak(Box::new(rustybuzz::Face::from_slice(bytes, index)?));
    faces.push((at, index, f));
    Some(f)
}

/// Bytes of the emoji `s` starts with, when it is made of several characters.
pub fn cluster_len(s: &str) -> Option<usize> {
    let regional = |c: char| ('\u{1F1E6}'..='\u{1F1FF}').contains(&c);
    let extends = |c: char| matches!(c, '\u{FE0F}' | '\u{20E3}' | '\u{1F3FB}'..='\u{1F3FF}' | '\u{E0020}'..='\u{E007F}');
    let mut it = s.char_indices().peekable();
    let (_, first) = it.next()?;
    let (_, second) = *it.peek()?;
    if regional(first) && regional(second) {
        return Some(first.len_utf8() + second.len_utf8());
    }
    if first.is_whitespace() || first.is_alphabetic() || extends(first) || !(extends(second) || second == '\u{200D}') {
        return None;
    }
    let mut end = first.len_utf8();
    let mut joined = false;
    for (i, c) in it {
        if !(joined || extends(c) || c == '\u{200D}') {
            break;
        }
        joined = c == '\u{200D}';
        end = i + c.len_utf8();
    }
    Some(end)
}

/// The glyphs that draw `s` as one emoji, each with its place in font units,
/// and the whole advance. None when the font has no joined form.
pub(crate) fn shape(face: &rustybuzz::Face<'_>, s: &str) -> Option<(Vec<(u16, f32, f32)>, f32)> {
    let mut buf = rustybuzz::UnicodeBuffer::new();
    buf.push_str(s);
    buf.guess_segment_properties();
    let out = rustybuzz::shape(face, &[], buf);
    let (mut x, mut glyphs, mut seen) = (0.0, Vec::new(), 0);
    let em = face.units_per_em() as f32;
    for (g, p) in out.glyph_infos().iter().zip(out.glyph_positions()) {
        if g.glyph_id == 0 {
            return None;
        }
        // Joiners stay behind as empty glyphs.
        let blank = face.glyph_hor_advance(GlyphId(g.glyph_id as u16)).unwrap_or(0) == 0 && p.x_offset == 0;
        if !blank || p.x_advance != 0 {
            glyphs.push((g.glyph_id as u16, x + p.x_offset as f32, p.y_offset as f32));
            seen += 1;
        }
        x += p.x_advance as f32;
    }
    // Parts drawn side by side aren't joined.
    (seen > 0 && x < em * 1.9 && glyphs.len() <= s.chars().count()).then_some((glyphs, x))
}

/// A `COLR` glyph at `em_px` pixels an em: premultiplied pixels, their size,
/// and the top left corner from the origin, y down.
pub(crate) fn paint(face: &ttf_parser::Face<'_>, id: u16, em_px: f32) -> Option<(Pixmap, f32, f32)> {
    let id = GlyphId(id);
    if !face.is_color_glyph(id) {
        return None;
    }
    let k = em_px / face.units_per_em() as f32;
    // Room for half an em around the em square; cropped below.
    let (pad, side) = ((em_px * 0.5).ceil(), (em_px * 2.5).ceil() as u32);
    let base = Transform::from_row(k, 0.0, 0.0, -k, pad, pad + em_px.ceil());
    let mut p = Painter { face, layers: vec![(Pixmap::new(side, side)?, BlendMode::SourceOver)], transforms: vec![base], clips: Vec::new(), path: None };
    face.paint_color_glyph(id, 0, RgbaColor::new(0, 0, 0, 255), &mut p)?;
    let img = p.layers.into_iter().next()?.0;
    let on = |x: u32, y: u32| img.pixel(x, y).is_some_and(|c| c.alpha() > 0);
    let all = || (0..side).flat_map(|y| (0..side).map(move |x| (x, y))).filter(|&(x, y)| on(x, y));
    let (x0, y0) = (all().map(|p| p.0).min()?, all().map(|p| p.1).min()?);
    let (x1, y1) = (all().map(|p| p.0).max()?, all().map(|p| p.1).max()?);
    let crop = img.clone_rect(tiny_skia::IntRect::from_ltrb(x0 as i32, y0 as i32, x1 as i32 + 1, y1 as i32 + 1)?)?;
    Some((crop, x0 as f32 - base.tx, y0 as f32 - base.ty))
}

struct Painter<'f, 'a> {
    face: &'f ttf_parser::Face<'a>,
    layers: Vec<(Pixmap, BlendMode)>,
    transforms: Vec<Transform>,
    clips: Vec<Mask>,
    /// The stored outline, in pixels.
    path: Option<Path>,
}

struct Outline(PathBuilder);

impl OutlineBuilder for Outline {
    fn move_to(&mut self, x: f32, y: f32) {
        self.0.move_to(x, y);
    }
    fn line_to(&mut self, x: f32, y: f32) {
        self.0.line_to(x, y);
    }
    fn quad_to(&mut self, x1: f32, y1: f32, x: f32, y: f32) {
        self.0.quad_to(x1, y1, x, y);
    }
    fn curve_to(&mut self, x1: f32, y1: f32, x2: f32, y2: f32, x: f32, y: f32) {
        self.0.cubic_to(x1, y1, x2, y2, x, y);
    }
    fn close(&mut self) {
        self.0.close();
    }
}

impl Painter<'_, '_> {
    fn now(&self) -> Transform {
        self.transforms.last().copied().unwrap_or_default()
    }

    /// Clip to `path` as well as what is clipped already.
    fn clip(&mut self, path: Option<Path>) {
        let side = self.layers[0].0.width();
        let mut m = match self.clips.last() {
            Some(m) => m.clone(),
            None => {
                let mut m = Mask::new(side, side).expect("the pixmap's size");
                m.data_mut().fill(255);
                m
            }
        };
        match path {
            Some(p) => m.intersect_path(&p, FillRule::Winding, true, Transform::identity()),
            None => m.data_mut().fill(0),
        }
        self.clips.push(m);
    }

    /// Fill the clip (or, with none, the outline) with a color for each point.
    fn fill(&mut self, color: impl Fn(f32, f32) -> Option<[f32; 4]>) {
        let own;
        let mask = match (self.clips.last(), &self.path) {
            (Some(m), _) => Some(m),
            (None, Some(p)) => {
                let side = self.layers[0].0.width();
                let mut m = Mask::new(side, side).expect("the pixmap's size");
                m.fill_path(p, FillRule::Winding, true, Transform::identity());
                own = m;
                Some(&own)
            }
            (None, None) => None,
        };
        let Some(back) = self.now().invert() else { return };
        let Some((layer, _)) = self.layers.last_mut() else { return };
        let w = layer.width() as usize;
        for (i, px) in layer.pixels_mut().iter_mut().enumerate() {
            let cover = mask.map_or(255, |m| m.data()[i]) as f32 / 255.0;
            if cover == 0.0 {
                continue;
            }
            let mut at = tiny_skia::Point::from_xy((i % w) as f32 + 0.5, (i / w) as f32 + 0.5);
            back.map_point(&mut at);
            let Some(c) = color(at.x, at.y) else { continue };
            let a = c[3] * cover;
            let over = |c: f32, d: u8| c * a + d as f32 * (1.0 - a);
            let na = (a * 255.0 + px.alpha() as f32 * (1.0 - a)).round().min(255.0);
            let f = |c: f32, d: u8| over(c, d).round().clamp(0.0, na) as u8;
            if let Some(p) = PremultipliedColorU8::from_rgba(f(c[0], px.red()), f(c[1], px.green()), f(c[2], px.blue()), na as u8) {
                *px = p;
            }
        }
    }
}

fn rgba(c: RgbaColor) -> [f32; 4] {
    [c.red as f32, c.green as f32, c.blue as f32, c.alpha as f32 / 255.0]
}

/// The color at `t` along a gradient.
fn along(stops: &[(f32, [f32; 4])], extend: colr::GradientExtend, t: f32) -> Option<[f32; 4]> {
    let (first, last) = (stops.first()?, stops.last()?);
    let span = last.0 - first.0;
    let mut t = t;
    if span > 0.0 {
        let u = (t - first.0) / span;
        t = match extend {
            colr::GradientExtend::Pad => t,
            colr::GradientExtend::Repeat => first.0 + u.rem_euclid(1.0) * span,
            colr::GradientExtend::Reflect => first.0 + (1.0 - (u.rem_euclid(2.0) - 1.0).abs()) * span,
        };
    }
    if t <= first.0 {
        return Some(first.1);
    }
    let i = stops.iter().position(|s| s.0 >= t).unwrap_or(stops.len());
    let (Some(a), Some(b)) = (stops.get(i.wrapping_sub(1)), stops.get(i)) else { return Some(last.1) };
    let u = if b.0 > a.0 { (t - a.0) / (b.0 - a.0) } else { 1.0 };
    Some(std::array::from_fn(|n| a.1[n] + (b.1[n] - a.1[n]) * u))
}

impl<'a> colr::Painter<'a> for Painter<'_, 'a> {
    fn outline_glyph(&mut self, id: GlyphId) {
        let mut o = Outline(PathBuilder::new());
        self.path = self.face.outline_glyph(id, &mut o).and_then(|_| o.0.finish()).and_then(|p| p.transform(self.now()));
    }

    fn paint(&mut self, paint: colr::Paint<'a>) {
        let sorted = |it: colr::GradientStopsIter<'_, '_>| {
            let mut v: Vec<(f32, [f32; 4])> = it.map(|s| (s.stop_offset, rgba(s.color))).collect();
            v.sort_by(|a, b| a.0.total_cmp(&b.0));
            v
        };
        let coords = self.face.variation_coordinates();
        match paint {
            colr::Paint::Solid(c) => self.fill(|_, _| Some(rgba(c))),
            colr::Paint::LinearGradient(g) => {
                let stops = sorted(g.stops(0, coords));
                // The colors run at a right angle to the line from p0 to p2.
                let (dx, dy, px, py) = (g.x1 - g.x0, g.y1 - g.y0, g.y2 - g.y0, g.x0 - g.x2);
                let len = px * px + py * py;
                let along_p = if len > 0.0 { (dx * px + dy * py) / len } else { 0.0 };
                let (vx, vy) = if len > 0.0 { (px * along_p, py * along_p) } else { (dx, dy) };
                let vv = vx * vx + vy * vy;
                if vv > 0.0 {
                    self.fill(|x, y| along(&stops, g.extend, ((x - g.x0) * vx + (y - g.y0) * vy) / vv));
                }
            }
            colr::Paint::RadialGradient(g) => {
                let stops = sorted(g.stops(0, coords));
                let (cdx, cdy, dr) = (g.x1 - g.x0, g.y1 - g.y0, g.r1 - g.r0);
                let a = cdx * cdx + cdy * cdy - dr * dr;
                // The largest t whose circle (radius not negative) is on the point.
                self.fill(|x, y| {
                    let (px, py) = (x - g.x0, y - g.y0);
                    let (b, c) = (px * cdx + py * cdy + g.r0 * dr, px * px + py * py - g.r0 * g.r0);
                    let ok = |t: f32| (g.r0 + t * dr >= 0.0).then_some(t);
                    let t = if a.abs() < 1e-6 {
                        (b.abs() > 1e-6).then(|| c / (2.0 * b)).and_then(ok)
                    } else {
                        let d = b * b - a * c;
                        (d >= 0.0).then(|| d.sqrt()).and_then(|q| {
                            let (t, u) = ((b + q) / a, (b - q) / a);
                            ok(t.max(u)).or_else(|| ok(t.min(u)))
                        })
                    };
                    along(&stops, g.extend, t?)
                });
            }
            colr::Paint::SweepGradient(g) => {
                let stops = sorted(g.stops(0, coords));
                // Angles in half turns, counterclockwise from the right.
                let span = g.end_angle - g.start_angle;
                self.fill(|x, y| {
                    let turn = ((y - g.center_y).atan2(x - g.center_x) / std::f32::consts::PI).rem_euclid(2.0);
                    along(&stops, g.extend, if span != 0.0 { (turn - g.start_angle) / span } else { 0.0 })
                });
            }
        }
    }

    fn push_clip(&mut self) {
        self.clip(self.path.clone());
    }

    fn push_clip_box(&mut self, b: colr::ClipBox) {
        let p = Rect::from_ltrb(b.x_min, b.y_min, b.x_max, b.y_max).and_then(|r| PathBuilder::from_rect(r).transform(self.now()));
        self.clip(p);
    }

    fn pop_clip(&mut self) {
        self.clips.pop();
    }

    fn push_layer(&mut self, mode: colr::CompositeMode) {
        use colr::CompositeMode as C;
        let mode = match mode {
            C::Clear => BlendMode::Clear,
            C::Source => BlendMode::Source,
            C::Destination => BlendMode::Destination,
            C::SourceOver => BlendMode::SourceOver,
            C::DestinationOver => BlendMode::DestinationOver,
            C::SourceIn => BlendMode::SourceIn,
            C::DestinationIn => BlendMode::DestinationIn,
            C::SourceOut => BlendMode::SourceOut,
            C::DestinationOut => BlendMode::DestinationOut,
            C::SourceAtop => BlendMode::SourceAtop,
            C::DestinationAtop => BlendMode::DestinationAtop,
            C::Xor => BlendMode::Xor,
            C::Plus => BlendMode::Plus,
            C::Screen => BlendMode::Screen,
            C::Overlay => BlendMode::Overlay,
            C::Darken => BlendMode::Darken,
            C::Lighten => BlendMode::Lighten,
            C::ColorDodge => BlendMode::ColorDodge,
            C::ColorBurn => BlendMode::ColorBurn,
            C::HardLight => BlendMode::HardLight,
            C::SoftLight => BlendMode::SoftLight,
            C::Difference => BlendMode::Difference,
            C::Exclusion => BlendMode::Exclusion,
            C::Multiply => BlendMode::Multiply,
            C::Hue => BlendMode::Hue,
            C::Saturation => BlendMode::Saturation,
            C::Color => BlendMode::Color,
            C::Luminosity => BlendMode::Luminosity,
        };
        let side = self.layers[0].0.width();
        self.layers.push((Pixmap::new(side, side).expect("the pixmap's size"), mode));
    }

    fn pop_layer(&mut self) {
        if self.layers.len() < 2 {
            return;
        }
        if let (Some((top, blend_mode)), Some((below, _))) = (self.layers.pop(), self.layers.last_mut()) {
            let how = PixmapPaint { blend_mode, ..Default::default() };
            below.draw_pixmap(0, 0, top.as_ref(), &how, Transform::identity(), None);
        }
    }

    fn push_transform(&mut self, t: ttf_parser::Transform) {
        let t = Transform::from_row(t.a, t.b, t.c, t.d, t.e, t.f);
        self.transforms.push(self.now().pre_concat(t));
    }

    fn pop_transform(&mut self) {
        self.transforms.pop();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn several_characters_make_one_emoji() {
        let len = |s: &str| cluster_len(s).map(|n| s[..n].chars().count());
        assert_eq!(len("\u{1F44D}\u{1F3FD} ok"), Some(2)); // thumbs up, medium skin
        assert_eq!(len("\u{1F1FA}\u{1F1F8}\u{1F1E8}\u{1F1E6}"), Some(2)); // US, then Canada
        assert_eq!(len("\u{1F468}\u{200D}\u{1F469}\u{200D}\u{1F467}x"), Some(5)); // family
        assert_eq!(len("1\u{FE0F}\u{20E3}2"), Some(3)); // keycap
        assert_eq!(len("\u{1F3F3}\u{FE0F}\u{200D}\u{1F308}"), Some(4)); // rainbow flag
        assert_eq!(len("\u{1F600}\u{1F600}"), None);
        assert_eq!(len("ab"), None);
        assert_eq!(len("\u{0915}\u{200D}\u{0937}"), None); // a letter's joiner
        assert_eq!(len(""), None);
    }
}
