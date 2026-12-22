use std::collections::BTreeMap;
use std::sync::Arc;

use emath::{GuiRounding as _, Vec2, vec2};

use crate::{
    TextureAtlas,
    mutex::{Mutex, RwLock},
    text::FontTweak,
};

// ----------------------------------------------------------------------------

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
#[cfg_attr(feature = "serde", derive(serde::Deserialize, serde::Serialize))]
pub struct UvRect {
    /// X/Y offset for nice rendering (unit: points).
    pub offset: Vec2,

    /// Screen size (in points) of this glyph.
    /// Note that the height is different from the font height.
    pub size: Vec2,

    /// Top left corner UV in texture.
    pub min: [u16; 2],

    /// Bottom right corner (exclusive).
    pub max: [u16; 2],

    /// CardMirror: a color glyph (emoji), painted untinted.
    pub color: bool,
}

impl UvRect {
    pub fn is_nothing(&self) -> bool {
        self.min == self.max
    }
}

#[derive(Clone, Copy, Debug, PartialEq)]
pub struct GlyphInfo {
    /// Used for pair-kerning.
    ///
    /// Doesn't need to be unique.
    /// Use `ab_glyph::GlyphId(0)` if you just want to have an id, and don't care.
    pub(crate) id: ab_glyph::GlyphId,

    /// Unit: points.
    pub advance_width: f32,

    /// Texture coordinates.
    pub uv_rect: UvRect,

    /// CardMirror: where the glyph crosses an underline (left and right, in
    /// points from its origin); the line breaks there. Equal = it doesn't.
    pub css_ink: [f32; 2],
}

/// CardMirror: an underline's distance below the baseline and its thickness,
/// for text of `size`, as Chromium draws it.
pub fn css_underline(size: f32) -> (f32, f32) {
    ((size / 20.0).ceil().max(1.0), (size / 10.0).floor().max(1.0))
}

impl Default for GlyphInfo {
    /// Basically a zero-width space.
    fn default() -> Self {
        Self {
            id: ab_glyph::GlyphId(0),
            advance_width: 0.0,
            uv_rect: Default::default(),
            css_ink: [0.0; 2],
        }
    }
}

// ----------------------------------------------------------------------------

/// A specific font with a size.
/// The interface uses points as the unit for everything.
pub struct FontImpl {
    name: String,
    ab_glyph_font: ab_glyph::FontArc,

    /// Maximum character height
    scale_in_pixels: f32,

    /// CardMirror: added after every character, in points.
    tracking: f32,

    /// CardMirror: pairs to kern by the font's `GPOS` table.
    gpos: Option<Box<ttf_parser::Face<'static>>>,

    /// CardMirror: the space, which browsers don't kern against.
    space: Option<ab_glyph::GlyphId>,

    /// CardMirror: `tabular-nums`.
    even_digits: bool,

    /// CardMirror: this is the color emoji font.
    emoji: Option<&'static rustybuzz::Face<'static>>,
    /// CardMirror: emoji of several characters, by their text.
    joined: RwLock<ahash::HashMap<String, Option<Arc<Joined>>>>,

    height_in_points: f32,

    // move each character by this much (hack)
    y_offset_in_points: f32,

    ascent: f32,
    pixels_per_point: f32,
    glyph_info_cache: RwLock<ahash::HashMap<char, GlyphInfo>>, // TODO(emilk): standard Mutex
    atlas: Arc<Mutex<TextureAtlas>>,
}

/// CardMirror: an emoji of several characters, drawn as one.
pub(crate) struct Joined {
    /// Usually one glyph; a few are drawn as halves.
    pub glyphs: Vec<UvRect>,
    pub advance: f32,
}

impl FontImpl {
    pub fn new(
        atlas: Arc<Mutex<TextureAtlas>>,
        pixels_per_point: f32,
        name: String,
        ab_glyph_font: ab_glyph::FontArc,
        scale_in_pixels: f32,
        tweak: FontTweak,
    ) -> Self {
        assert!(
            scale_in_pixels > 0.0,
            "scale_in_pixels is smaller than 0, got: {scale_in_pixels:?}"
        );
        assert!(
            pixels_per_point > 0.0,
            "pixels_per_point must be greater than 0, got: {pixels_per_point:?}"
        );

        use ab_glyph::{Font as _, ScaleFont as _};
        let scaled = ab_glyph_font.as_scaled(scale_in_pixels);
        let ascent = (scaled.ascent() / pixels_per_point).round_ui();
        let descent = (scaled.descent() / pixels_per_point).round_ui();
        let line_gap = (scaled.line_gap() / pixels_per_point).round_ui();

        // Tweak the scale as the user desired
        let scale_in_pixels = scale_in_pixels * tweak.scale;
        let scale_in_points = scale_in_pixels / pixels_per_point;

        let baseline_offset = (scale_in_points * tweak.baseline_offset_factor).round_ui();

        let y_offset_points =
            ((scale_in_points * tweak.y_offset_factor) + tweak.y_offset).round_ui();

        // Center scaled glyphs properly:
        let height = ascent + descent;
        let y_offset_points = y_offset_points - (1.0 - tweak.scale) * 0.5 * height;

        // Round to an even number of physical pixels to get even kerning.
        // See https://github.com/emilk/egui/issues/382
        let scale_in_pixels = scale_in_pixels.round();

        // Round to closest pixel:
        let y_offset_in_points = (y_offset_points * pixels_per_point).round() / pixels_per_point;

        Self {
            name,
            ab_glyph_font,
            scale_in_pixels,
            tracking: 0.0,
            gpos: None,
            space: None,
            even_digits: false,
            emoji: None,
            joined: Default::default(),
            height_in_points: ascent - descent + line_gap,
            y_offset_in_points,
            ascent: ascent + baseline_offset,
            pixels_per_point,
            glyph_info_cache: Default::default(),
            atlas,
        }
    }

    /// CardMirror: laid out as a browser does (see `VariableFont`).
    pub(crate) fn is_exact(&self) -> bool {
        self.space.is_some()
    }

    /// CardMirror: how far the font reaches below its baseline, in points; 0
    /// unless it is laid out as a browser does.
    pub(crate) fn css_descent(&self) -> f32 {
        use ab_glyph::{Font as _, ScaleFont as _};
        if !self.is_exact() {
            return 0.0;
        }
        -self.ab_glyph_font.as_scaled(self.scale_in_pixels).descent() / self.pixels_per_point
    }

    pub(crate) fn emoji(mut self, font: Option<(&'static [u8], u32)>) -> Self {
        self.emoji = font.and_then(|(bytes, index)| super::emoji::face(bytes, index));
        self
    }

    /// CardMirror: an emoji of several characters, if the font draws it as one.
    fn joined(&self, s: &str) -> Option<Arc<Joined>> {
        let face = self.emoji?;
        if let Some(j) = self.joined.read().get(s) {
            return j.clone();
        }
        let made = super::emoji::shape(face, s).map(|(parts, advance)| {
            let k = self.em_px()? / face.units_per_em() as f32 / self.pixels_per_point;
            let glyphs = parts.into_iter().map(|(id, x, y)| {
                let mut uv = self.allocate_glyph(ab_glyph::GlyphId(id)).uv_rect;
                uv.offset += vec2(x * k, -y * k);
                uv
            });
            Some(Arc::new(Joined { glyphs: glyphs.collect(), advance: advance * k }))
        });
        let made = made.flatten();
        self.joined.write().insert(s.to_owned(), made.clone());
        made
    }

    /// Pixels an em.
    fn em_px(&self) -> Option<f32> {
        use ab_glyph::Font as _;
        Some(self.scale_in_pixels * self.ab_glyph_font.units_per_em()? / self.ab_glyph_font.height_unscaled())
    }

    /// CardMirror: at exactly this size, spaced and kerned as the OS does.
    pub(crate) fn exact(mut self, scale_in_pixels: f32, tracking: f32, even_digits: bool, bytes: &'static [u8], index: u32) -> Self {
        self.scale_in_pixels = scale_in_pixels;
        self.tracking = tracking;
        self.gpos = ttf_parser::Face::parse(bytes, index).ok().filter(|f| f.tables().gpos.is_some_and(|g| g.features.into_iter().any(|f| f.tag == ttf_parser::Tag::from_bytes(b"kern")))).map(Box::new);
        use ab_glyph::Font as _;
        self.even_digits = even_digits;
        self.space = Some(self.ab_glyph_font.glyph_id(' '));
        self
    }

    /// CardMirror: the `kern` feature's adjustment for a pair, in font units.
    fn gpos_kerning(face: &ttf_parser::Face<'_>, a: u16, b: u16) -> Option<i16> {
        use ttf_parser::gpos::{PairAdjustment, PositioningSubtable};
        let gpos = face.tables().gpos?;
        let (a, b) = (ttf_parser::GlyphId(a), ttf_parser::GlyphId(b));
        let kern = ttf_parser::Tag::from_bytes(b"kern");
        let feature = gpos.features.into_iter().find(|f| f.tag == kern)?;
        for i in feature.lookup_indices {
            let Some(lookup) = gpos.lookups.get(i) else { continue };
            for sub in lookup.subtables.into_iter::<PositioningSubtable<'_>>() {
                let PositioningSubtable::Pair(pair) = sub else { continue };
                let Some(at) = pair.coverage().get(a) else { continue };
                // The first subtable covering the pair decides.
                match pair {
                    PairAdjustment::Format1 { sets, .. } => {
                        if let Some((v, _)) = sets.get(at).and_then(|s| s.get(b)) {
                            return Some(v.x_advance);
                        }
                    }
                    PairAdjustment::Format2 { classes, matrix, .. } => {
                        return matrix.get((classes.0.get(a), classes.1.get(b))).map(|v| v.0.x_advance);
                    }
                }
            }
        }
        None
    }

    /// Code points that will always be replaced by the replacement character.
    ///
    /// See also [`invisible_char`].
    fn ignore_character(&self, chr: char) -> bool {
        use crate::text::FontDefinitions;

        if !FontDefinitions::builtin_font_names().contains(&self.name.as_str()) {
            return false;
        }

        matches!(
            chr,
            // Strip out a religious symbol with secondary nefarious interpretation:
            '\u{534d}' | '\u{5350}' |

            // Ignore ubuntu-specific stuff in `Ubuntu-Light.ttf`:
            '\u{E0FF}' | '\u{EFFD}' | '\u{F0FF}' | '\u{F200}'
        )
    }

    /// An un-ordered iterator over all supported characters.
    fn characters(&self) -> impl Iterator<Item = char> + '_ {
        use ab_glyph::Font as _;
        self.ab_glyph_font
            .codepoint_ids()
            .map(|(_, chr)| chr)
            .filter(|&chr| !self.ignore_character(chr))
    }

    /// `\n` will result in `None`
    fn glyph_info(&self, c: char) -> Option<GlyphInfo> {
        {
            if let Some(glyph_info) = self.glyph_info_cache.read().get(&c) {
                return Some(*glyph_info);
            }
        }

        if self.ignore_character(c) {
            return None; // these will result in the replacement character when rendering
        }

        if c == '\t' {
            if let Some(space) = self.glyph_info(' ') {
                let glyph_info = GlyphInfo {
                    advance_width: crate::text::TAB_SIZE as f32 * space.advance_width,
                    ..space
                };
                self.glyph_info_cache.write().insert(c, glyph_info);
                return Some(glyph_info);
            }
        }

        if c == '\u{2009}' {
            // Thin space, often used as thousands deliminator: 1 234 567 890
            // https://www.compart.com/en/unicode/U+2009
            // https://en.wikipedia.org/wiki/Thin_space

            if let Some(space) = self.glyph_info(' ') {
                let em = self.height_in_points; // TODO(emilk): is this right?
                let advance_width = f32::min(em / 6.0, space.advance_width * 0.5);
                let glyph_info = GlyphInfo {
                    advance_width,
                    ..space
                };
                self.glyph_info_cache.write().insert(c, glyph_info);
                return Some(glyph_info);
            }
        }

        if invisible_char(c) {
            let glyph_info = GlyphInfo::default();
            self.glyph_info_cache.write().insert(c, glyph_info);
            return Some(glyph_info);
        }

        // Add new character:
        use ab_glyph::Font as _;
        let glyph_id = self.ab_glyph_font.glyph_id(c);

        if glyph_id.0 == 0 {
            None // unsupported character
        } else {
            let mut glyph_info = self.allocate_glyph(glyph_id);
            if self.even_digits && c.is_ascii_digit() && c != '0' {
                if let Some(zero) = self.glyph_info('0') {
                    // Centered in the width of a 0.
                    glyph_info.uv_rect.offset.x += (zero.advance_width - glyph_info.advance_width) / 2.0;
                    glyph_info.advance_width = zero.advance_width;
                }
            }
            self.glyph_info_cache.write().insert(c, glyph_info);
            Some(glyph_info)
        }
    }

    #[inline]
    pub fn pair_kerning(
        &self,
        last_glyph_id: ab_glyph::GlyphId,
        glyph_id: ab_glyph::GlyphId,
    ) -> f32 {
        use ab_glyph::{Font as _, ScaleFont as _};
        if self.space == Some(last_glyph_id) || self.space == Some(glyph_id) {
            return 0.0;
        }
        if let Some(face) = &self.gpos {
            let units = Self::gpos_kerning(face, last_glyph_id.0, glyph_id.0).unwrap_or(0);
            let per_unit = self.scale_in_pixels / self.ab_glyph_font.height_unscaled();
            return units as f32 * per_unit / self.pixels_per_point;
        }
        self.ab_glyph_font
            .as_scaled(self.scale_in_pixels)
            .kern(last_glyph_id, glyph_id)
            / self.pixels_per_point
    }

    /// Height of one row of text in points.
    ///
    /// Returns a value rounded to [`emath::GUI_ROUNDING`].
    #[inline(always)]
    pub fn row_height(&self) -> f32 {
        self.height_in_points
    }

    #[inline(always)]
    pub fn pixels_per_point(&self) -> f32 {
        self.pixels_per_point
    }

    /// This is the distance from the top to the baseline.
    ///
    /// Unit: points.
    #[inline(always)]
    pub fn ascent(&self) -> f32 {
        self.ascent
    }

    fn allocate_glyph(&self, glyph_id: ab_glyph::GlyphId) -> GlyphInfo {
        assert!(glyph_id.0 != 0, "Can't allocate glyph for id 0");
        use ab_glyph::{Font as _, ScaleFont as _};

        let glyph = glyph_id.with_scale_and_position(
            self.scale_in_pixels,
            ab_glyph::Point { x: 0.0, y: 0.0 },
        );

        // The underline's band, in pixels below the baseline.
        let css_size = self.scale_in_pixels / self.pixels_per_point / (self.ab_glyph_font.height_unscaled() / self.ab_glyph_font.units_per_em().unwrap_or(1000.0));
        let (gap, thick) = css_underline(css_size);
        let band = (gap * self.pixels_per_point, (gap + thick) * self.pixels_per_point);
        let mut ink = (f32::INFINITY, f32::NEG_INFINITY);
        let exact = self.is_exact();

        // CardMirror: a bitmap emoji (its outline is blank) in color.
        let color = self.color_glyph(glyph_id);
        let uv_rect = if color.is_some() { color } else { self.ab_glyph_font.outline_glyph(glyph).map(|glyph| {
            let bb = glyph.px_bounds();
            let glyph_width = bb.width() as usize;
            let glyph_height = bb.height() as usize;
            if glyph_width == 0 || glyph_height == 0 {
                UvRect::default()
            } else {
                let glyph_pos = {
                    let atlas = &mut self.atlas.lock();
                    let text_alpha_from_coverage = atlas.text_alpha_from_coverage;
                    let (glyph_pos, image) = atlas.allocate((glyph_width, glyph_height));
                    glyph.draw(|x, y, v| {
                        if exact && v > 0.3 {
                            let line = bb.min.y + y as f32;
                            if line >= band.0 && line < band.1 {
                                let at = bb.min.x + x as f32;
                                ink = (ink.0.min(at), ink.1.max(at + 1.0));
                            }
                        }
                        if 0.0 < v {
                            let px = glyph_pos.0 + x as usize;
                            let py = glyph_pos.1 + y as usize;
                            image[(px, py)] = text_alpha_from_coverage.color_from_coverage(v);
                        }
                    });
                    glyph_pos
                };

                let offset_in_pixels = vec2(bb.min.x, bb.min.y);
                let offset =
                    offset_in_pixels / self.pixels_per_point + self.y_offset_in_points * Vec2::Y;
                UvRect {
                    offset,
                    size: vec2(glyph_width as f32, glyph_height as f32) / self.pixels_per_point,
                    min: [glyph_pos.0 as u16, glyph_pos.1 as u16],
                    max: [
                        (glyph_pos.0 + glyph_width) as u16,
                        (glyph_pos.1 + glyph_height) as u16,
                    ],
                    color: false,
                }
            }
        }) };
        let uv_rect = uv_rect.unwrap_or_default();

        let advance_width_in_points = self
            .ab_glyph_font
            .as_scaled(self.scale_in_pixels)
            .h_advance(glyph_id)
            / self.pixels_per_point
            + self.tracking;

        GlyphInfo {
            id: glyph_id,
            advance_width: advance_width_in_points,
            uv_rect,
            css_ink: if ink.0 < ink.1 { [ink.0 / self.pixels_per_point, ink.1 / self.pixels_per_point] } else { [0.0; 2] },
        }
    }
}

impl FontImpl {
    /// CardMirror: a glyph's PNG strike (Apple Color Emoji, Noto Color Emoji),
    /// scaled to the text and put in the atlas in color, sitting on the
    /// baseline like Chromium's emoji.
    fn color_glyph(&self, glyph_id: ab_glyph::GlyphId) -> Option<UvRect> {
        use ab_glyph::{Font as _, ScaleFont as _};
        let font = &self.ab_glyph_font;
        let upem = font.units_per_em()?;
        let em_px = self.scale_in_pixels * upem / font.height_unscaled();
        if let Some((img, left, top)) = self.emoji.and_then(|f| super::emoji::paint(f, glyph_id.0, em_px)) {
            let (w, h) = (img.width() as usize, img.height() as usize);
            let atlas = &mut self.atlas.lock();
            let (at, image) = atlas.allocate((w, h));
            for (i, p) in img.pixels().iter().enumerate() {
                image[(at.0 + i % w, at.1 + i / w)] = crate::Color32::from_rgba_premultiplied(p.red(), p.green(), p.blue(), p.alpha());
            }
            return Some(UvRect {
                offset: vec2(left, top) / self.pixels_per_point + self.y_offset_in_points * Vec2::Y,
                size: vec2(w as f32, h as f32) / self.pixels_per_point,
                min: [at.0 as u16, at.1 as u16],
                max: [(at.0 + w) as u16, (at.1 + h) as u16],
                color: true,
            });
        }
        let want = em_px.ceil().clamp(1.0, 512.0) as u16;
        let img = font.glyph_raster_image2(glyph_id, want);
        let img = img?;
        if !matches!(img.format, ab_glyph::GlyphImageFormat::Png) {
            return None;
        }
        let mut dec = png::Decoder::new(std::io::Cursor::new(img.data));
        dec.set_transformations(png::Transformations::EXPAND | png::Transformations::STRIP_16);
        let mut reader = dec.read_info().ok()?;
        let mut buf = vec![0; reader.output_buffer_size()];
        let info = reader.next_frame(&mut buf).ok()?;
        let (sw, sh) = (info.width as usize, info.height as usize);
        let chans = match info.color_type {
            png::ColorType::Rgba => 4,
            png::ColorType::Rgb => 3,
            png::ColorType::GrayscaleAlpha => 2,
            png::ColorType::Grayscale => 1,
            png::ColorType::Indexed => return None,
        };
        if sw == 0 || sh == 0 {
            return None;
        }
        let px = |x: usize, y: usize| -> [f32; 4] {
            let i = (y * sw + x) * chans;
            let b = &buf[i..i + chans];
            match chans {
                4 => [b[0] as f32, b[1] as f32, b[2] as f32, b[3] as f32],
                3 => [b[0] as f32, b[1] as f32, b[2] as f32, 255.0],
                2 => [b[0] as f32, b[0] as f32, b[0] as f32, b[1] as f32],
                _ => [b[0] as f32, b[0] as f32, b[0] as f32, 255.0],
            }
        };
        // The strike's size at this text size.
        let k = em_px / img.pixels_per_em.max(1) as f32;
        let (dw, dh) = (((sw as f32) * k).round().max(1.0) as usize, ((sh as f32) * k).round().max(1.0) as usize);
        let glyph_pos = {
            let atlas = &mut self.atlas.lock();
            let (glyph_pos, image) = atlas.allocate((dw, dh));
            // Box filter: each target pixel averages the source pixels it covers
            // (premultiplied, so edges don't darken).
            for ty in 0..dh {
                let (y0, y1) = ((ty as f32 / k) as usize, (((ty + 1) as f32 / k).ceil() as usize).clamp(1, sh));
                for tx in 0..dw {
                    let (x0, x1) = ((tx as f32 / k) as usize, (((tx + 1) as f32 / k).ceil() as usize).clamp(1, sw));
                    let mut acc = [0.0f32; 4];
                    let mut n = 0.0;
                    for y in y0.min(sh - 1)..y1.max(y0 + 1).min(sh) {
                        for x in x0.min(sw - 1)..x1.max(x0 + 1).min(sw) {
                            let p = px(x, y);
                            let a = p[3] / 255.0;
                            acc[0] += p[0] * a;
                            acc[1] += p[1] * a;
                            acc[2] += p[2] * a;
                            acc[3] += p[3];
                            n += 1.0;
                        }
                    }
                    if n > 0.0 {
                        let c = |v: f32| (v / n).round().clamp(0.0, 255.0) as u8;
                        image[(glyph_pos.0 + tx, glyph_pos.1 + ty)] = crate::Color32::from_rgba_premultiplied(c(acc[0]), c(acc[1]), c(acc[2]), c(acc[3]));
                    }
                }
            }
            glyph_pos
        };
        // The strike's origin is its bottom-left, offset from the baseline.
        let scaled = font.as_scaled(self.scale_in_pixels);
        let descent = -scaled.descent();
        let left = img.origin.x * k;
        // macOS draws Apple's emoji an eighth of the text size below the baseline
        // (measured in Chrome, 12 to 200 px); the font itself doesn't say so.
        let sbix = self.emoji.is_some_and(|f| f.tables().sbix.is_some());
        let bottom = -img.origin.y * k + if sbix { em_px / 8.0 } else { 0.0 };
        let top = bottom - dh as f32;
        let _ = descent;
        let offset = vec2(left, top) / self.pixels_per_point + self.y_offset_in_points * Vec2::Y;
        Some(UvRect {
            offset,
            size: vec2(dw as f32, dh as f32) / self.pixels_per_point,
            min: [glyph_pos.0 as u16, glyph_pos.1 as u16],
            max: [(glyph_pos.0 + dw) as u16, (glyph_pos.1 + dh) as u16],
            color: true,
        })
    }
}

type FontIndex = usize;

// TODO(emilk): rename?
/// Wrapper over multiple [`FontImpl`] (e.g. a primary + fallbacks for emojis)
pub struct Font {
    fonts: Vec<Arc<FontImpl>>,

    /// Lazily calculated.
    characters: Option<BTreeMap<char, Vec<String>>>,

    replacement_glyph: (FontIndex, GlyphInfo),
    pixels_per_point: f32,
    row_height: f32,
    glyph_info_cache: ahash::HashMap<char, (FontIndex, GlyphInfo)>,
}

impl Font {
    /// CardMirror: laid out as a browser does (see `VariableFont`).
    pub(crate) fn is_exact(&self) -> bool {
        self.fonts.first().is_some_and(|f| f.is_exact())
    }

    pub fn new(fonts: Vec<Arc<FontImpl>>) -> Self {
        if fonts.is_empty() {
            return Self {
                fonts,
                characters: None,
                replacement_glyph: Default::default(),
                pixels_per_point: 1.0,
                row_height: 0.0,
                glyph_info_cache: Default::default(),
            };
        }

        let pixels_per_point = fonts[0].pixels_per_point();
        let row_height = fonts[0].row_height();

        let mut slf = Self {
            fonts,
            characters: None,
            replacement_glyph: Default::default(),
            pixels_per_point,
            row_height,
            glyph_info_cache: Default::default(),
        };

        const PRIMARY_REPLACEMENT_CHAR: char = '◻'; // white medium square
        const FALLBACK_REPLACEMENT_CHAR: char = '?'; // fallback for the fallback

        let replacement_glyph = slf
            .glyph_info_no_cache_or_fallback(PRIMARY_REPLACEMENT_CHAR)
            .or_else(|| slf.glyph_info_no_cache_or_fallback(FALLBACK_REPLACEMENT_CHAR))
            .unwrap_or_else(|| {
                #[cfg(feature = "log")]
                log::warn!(
                    "Failed to find replacement characters {PRIMARY_REPLACEMENT_CHAR:?} or {FALLBACK_REPLACEMENT_CHAR:?}. Will use empty glyph."
                );
                (0, GlyphInfo::default())
            });
        slf.replacement_glyph = replacement_glyph;

        slf
    }

    pub fn preload_characters(&mut self, s: &str) {
        for c in s.chars() {
            self.glyph_info(c);
        }
    }

    pub fn preload_common_characters(&mut self) {
        // Preload the printable ASCII characters [32, 126] (which excludes control codes):
        const FIRST_ASCII: usize = 32; // 32 == space
        const LAST_ASCII: usize = 126;
        for c in (FIRST_ASCII..=LAST_ASCII).map(|c| c as u8 as char) {
            self.glyph_info(c);
        }
        self.glyph_info('°');
        self.glyph_info(crate::text::PASSWORD_REPLACEMENT_CHAR);
    }

    /// All supported characters, and in which font they are available in.
    pub fn characters(&mut self) -> &BTreeMap<char, Vec<String>> {
        self.characters.get_or_insert_with(|| {
            let mut characters: BTreeMap<char, Vec<String>> = Default::default();
            for font in &self.fonts {
                for chr in font.characters() {
                    characters.entry(chr).or_default().push(font.name.clone());
                }
            }
            characters
        })
    }

    #[inline(always)]
    pub fn round_to_pixel(&self, point: f32) -> f32 {
        (point * self.pixels_per_point).round() / self.pixels_per_point
    }

    /// Height of one row of text. In points.
    ///
    /// Returns a value rounded to [`emath::GUI_ROUNDING`].
    #[inline(always)]
    pub fn row_height(&self) -> f32 {
        self.row_height
    }

    pub fn uv_rect(&self, c: char) -> UvRect {
        self.glyph_info_cache
            .get(&c)
            .map(|gi| gi.1.uv_rect)
            .unwrap_or_default()
    }

    /// Width of this character in points.
    pub fn glyph_width(&mut self, c: char) -> f32 {
        self.glyph_info(c).1.advance_width
    }

    /// Can we display this glyph?
    pub fn has_glyph(&mut self, c: char) -> bool {
        self.glyph_info(c) != self.replacement_glyph // TODO(emilk): this is a false negative if the user asks about the replacement character itself 🤦‍♂️
    }

    /// Can we display all the glyphs in this text?
    pub fn has_glyphs(&mut self, s: &str) -> bool {
        s.chars().all(|c| self.has_glyph(c))
    }

    /// `\n` will (intentionally) show up as the replacement character.
    fn glyph_info(&mut self, c: char) -> (FontIndex, GlyphInfo) {
        if let Some(font_index_glyph_info) = self.glyph_info_cache.get(&c) {
            return *font_index_glyph_info;
        }

        let font_index_glyph_info = self.glyph_info_no_cache_or_fallback(c);
        let font_index_glyph_info = font_index_glyph_info.unwrap_or(self.replacement_glyph);
        self.glyph_info_cache.insert(c, font_index_glyph_info);
        font_index_glyph_info
    }

    #[inline]
    pub(crate) fn font_impl_and_glyph_info(&mut self, c: char) -> (Option<&FontImpl>, GlyphInfo) {
        if self.fonts.is_empty() {
            return (None, self.replacement_glyph.1);
        }
        let (font_index, glyph_info) = self.glyph_info(c);
        let font_impl = &self.fonts[font_index];
        (Some(font_impl), glyph_info)
    }

    /// CardMirror: an emoji of several characters, if a font here draws it as one.
    pub(crate) fn joined(&self, s: &str) -> Option<(&FontImpl, Arc<Joined>)> {
        self.fonts.iter().find_map(|f| Some((&**f, f.joined(s)?)))
    }

    pub(crate) fn ascent(&self) -> f32 {
        if let Some(first) = self.fonts.first() {
            first.ascent()
        } else {
            self.row_height
        }
    }

    fn glyph_info_no_cache_or_fallback(&mut self, c: char) -> Option<(FontIndex, GlyphInfo)> {
        for (font_index, font_impl) in self.fonts.iter().enumerate() {
            if let Some(glyph_info) = font_impl.glyph_info(c) {
                self.glyph_info_cache.insert(c, (font_index, glyph_info));
                return Some((font_index, glyph_info));
            }
        }
        None
    }
}

/// Code points that will always be invisible (zero width).
///
/// See also [`FontImpl::ignore_character`].
#[inline]
fn invisible_char(c: char) -> bool {
    if c == '\r' {
        // A character most vile and pernicious. Don't display it.
        return true;
    }

    // See https://github.com/emilk/egui/issues/336

    // From https://www.fileformat.info/info/unicode/category/Cf/list.htm

    // TODO(emilk): heed bidi characters

    matches!(
        c,
        '\u{200B}' // ZERO WIDTH SPACE
            | '\u{200C}' // ZERO WIDTH NON-JOINER
            | '\u{200D}' // ZERO WIDTH JOINER
            | '\u{FE0E}' // TEXT PRESENTATION SELECTOR (CardMirror)
            | '\u{FE0F}' // EMOJI PRESENTATION SELECTOR (CardMirror)
            | '\u{200E}' // LEFT-TO-RIGHT MARK
            | '\u{200F}' // RIGHT-TO-LEFT MARK
            | '\u{202A}' // LEFT-TO-RIGHT EMBEDDING
            | '\u{202B}' // RIGHT-TO-LEFT EMBEDDING
            | '\u{202C}' // POP DIRECTIONAL FORMATTING
            | '\u{202D}' // LEFT-TO-RIGHT OVERRIDE
            | '\u{202E}' // RIGHT-TO-LEFT OVERRIDE
            | '\u{2060}' // WORD JOINER
            | '\u{2061}' // FUNCTION APPLICATION
            | '\u{2062}' // INVISIBLE TIMES
            | '\u{2063}' // INVISIBLE SEPARATOR
            | '\u{2064}' // INVISIBLE PLUS
            | '\u{2066}' // LEFT-TO-RIGHT ISOLATE
            | '\u{2067}' // RIGHT-TO-LEFT ISOLATE
            | '\u{2068}' // FIRST STRONG ISOLATE
            | '\u{2069}' // POP DIRECTIONAL ISOLATE
            | '\u{206A}' // INHIBIT SYMMETRIC SWAPPING
            | '\u{206B}' // ACTIVATE SYMMETRIC SWAPPING
            | '\u{206C}' // INHIBIT ARABIC FORM SHAPING
            | '\u{206D}' // ACTIVATE ARABIC FORM SHAPING
            | '\u{206E}' // NATIONAL DIGIT SHAPES
            | '\u{206F}' // NOMINAL DIGIT SHAPES
            | '\u{FEFF}' // ZERO WIDTH NO-BREAK SPACE
    )
}
