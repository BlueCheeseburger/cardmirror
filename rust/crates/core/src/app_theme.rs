//! Theme colors (`app-theme.ts`): one to three seed colors and an intensity
//! turned into the frame's colors (surfaces, borders, text, hover, accent),
//! for the light and the dark theme. Built in OKLCH so equal steps look equal
//! across hues, then fitted into sRGB. Text is pushed away from the surface
//! it sits on until it reads, so no choice of color can make it unreadable.

use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;

/// A seed: hue in degrees, vividness from 0 (grey) to 1, and an optional
/// depth (its OKLCH lightness; lower is deeper).
#[derive(Clone, Copy, Debug, PartialEq, Serialize, Deserialize)]
pub struct Seed {
    pub h: f64,
    pub c: f64,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub l: Option<f64>,
}

pub const PALE: f64 = 0.85;
pub const STANDARD: f64 = 0.72;
pub const DEEP: f64 = 0.3;
pub const MAX_COLORS: usize = 3;

impl Seed {
    pub const fn new(h: f64, c: f64) -> Self {
        Seed { h, c, l: None }
    }

    pub fn depth(&self) -> f64 {
        self.l.unwrap_or(STANDARD)
    }

    /// The standard depth is stored as none, so a color brought back to it
    /// matches the presets again.
    pub fn with_depth(self, l: f64) -> Self {
        let l = l.clamp(DEEP, PALE);
        Seed { l: ((l - STANDARD).abs() >= 0.005).then_some(l), ..self }
    }

    fn deepening(&self) -> f64 {
        STANDARD - self.depth()
    }

    /// How it is drawn in the picker.
    pub fn display(&self) -> Rgb {
        oklch(self.depth(), 0.17 * self.c.clamp(0.0, 1.0), self.h)
    }
}

#[derive(Clone, Debug, PartialEq, Serialize, Deserialize)]
#[serde(default)]
pub struct Theme {
    /// None = the built-in colors.
    pub colors: Vec<Seed>,
    pub intensity: f64,
    pub grain: f64,
}

impl Default for Theme {
    fn default() -> Self {
        Theme { colors: Vec::new(), intensity: 0.5, grain: 0.0 }
    }
}

impl Theme {
    /// A stored theme with everything in range.
    pub fn clean(mut self) -> Self {
        self.colors.retain(|c| c.h.is_finite() && c.c.is_finite());
        self.colors.truncate(MAX_COLORS);
        for c in &mut self.colors {
            let s = Seed::new(c.h.rem_euclid(360.0), c.c.clamp(0.0, 1.0));
            *c = c.l.filter(|l| l.is_finite()).map_or(s, |l| s.with_depth(l));
        }
        self.intensity = if self.intensity.is_finite() { self.intensity.clamp(0.0, 1.0) } else { 0.5 };
        self.grain = if self.grain.is_finite() { self.grain.clamp(0.0, 1.0) } else { 0.0 };
        self
    }
}

pub type Rgb = [u8; 3];

/// Name, lightness with no tint, its change at full strength, chroma at full
/// strength.
type Surface = (&'static str, f64, f64, f64);
const LIGHT_SURFACES: [Surface; 11] = [
    ("bg", 1.0, -0.03, 0.022),
    ("bg-soft", 0.976, -0.03, 0.028),
    ("surface-soft", 0.985, -0.035, 0.03),
    ("surface", 0.962, -0.09, 0.075),
    ("surface-alt", 0.94, -0.08, 0.07),
    ("border", 0.83, -0.07, 0.06),
    ("border-soft", 0.86, -0.08, 0.06),
    ("divider", 0.905, -0.075, 0.055),
    ("divider-faint", 0.94, -0.07, 0.05),
    ("hover", 0.937, -0.1, 0.07),
    ("hover-strong", 0.905, -0.105, 0.075),
];
const DARK_SURFACES: [Surface; 11] = [
    ("bg", 0.218, 0.012, 0.03),
    ("bg-soft", 0.25, 0.012, 0.032),
    ("surface-soft", 0.236, 0.012, 0.032),
    ("surface", 0.27, 0.03, 0.05),
    ("surface-alt", 0.303, 0.03, 0.05),
    ("border", 0.41, 0.02, 0.05),
    ("border-soft", 0.35, 0.02, 0.05),
    ("divider", 0.31, 0.02, 0.045),
    ("divider-faint", 0.283, 0.015, 0.04),
    ("hover", 0.32, 0.03, 0.055),
    ("hover-strong", 0.37, 0.03, 0.06),
];

/// Name, lightness, chroma at full strength, the surface it must read on and
/// the least contrast there.
type Text = (&'static str, f64, f64, &'static str, f64);
const LIGHT_TEXT: [Text; 5] = [
    ("text", 0.25, 0.04, "hover-strong", 9.0),
    ("text-strong", 0.13, 0.03, "hover-strong", 12.0),
    ("text-secondary", 0.45, 0.045, "surface-alt", 5.5),
    ("text-muted", 0.51, 0.045, "surface", 4.6),
    ("text-faint", 0.62, 0.04, "surface", 3.1),
];
const DARK_TEXT: [Text; 5] = [
    ("text", 0.92, 0.02, "hover-strong", 8.0),
    ("text-strong", 1.0, 0.0, "hover-strong", 9.0),
    ("text-secondary", 0.78, 0.03, "surface-alt", 5.5),
    ("text-muted", 0.68, 0.03, "surface", 4.6),
    ("text-faint", 0.57, 0.03, "surface", 3.1),
];

/// Below this vividness a seed is grey: it tints nothing and leaves the
/// accent alone.
const GREY: f64 = 0.12;

fn linear(l: f64, c: f64, h: f64) -> [f64; 3] {
    let (a, b) = (c * h.to_radians().cos(), c * h.to_radians().sin());
    let l_ = (l + 0.3963377774 * a + 0.2158037573 * b).powi(3);
    let m = (l - 0.1055613458 * a - 0.0638541728 * b).powi(3);
    let s = (l - 0.0894841775 * a - 1.291485548 * b).powi(3);
    [
        4.0767416621 * l_ - 3.3077115913 * m + 0.2309699292 * s,
        -1.2684380046 * l_ + 2.6097574011 * m - 0.3413193965 * s,
        -0.0041960863 * l_ - 0.7034186147 * m + 1.707614701 * s,
    ]
}

/// An OKLCH color in sRGB, its chroma lowered until it fits.
pub fn oklch(l: f64, c: f64, h: f64) -> Rgb {
    let l = l.clamp(0.0, 1.0);
    let fits = |v: &[f64; 3]| v.iter().all(|v| (-1e-4..=1.0001).contains(v));
    let mut v = linear(l, c, h);
    if !fits(&v) {
        let (mut lo, mut hi) = (0.0, c);
        for _ in 0..18 {
            let mid = (lo + hi) / 2.0;
            if fits(&linear(l, mid, h)) { lo = mid } else { hi = mid }
        }
        v = linear(l, lo, h);
    }
    v.map(|x| {
        let x = x.clamp(0.0, 1.0);
        ((if x <= 0.0031308 { 12.92 * x } else { 1.055 * x.powf(1.0 / 2.4) - 0.055 }) * 255.0).round() as u8
    })
}

/// The WCAG contrast ratio of two colors.
pub fn contrast(a: Rgb, b: Rgb) -> f64 {
    let lum = |c: Rgb| {
        let [r, g, b] = c.map(|v| {
            let v = f64::from(v) / 255.0;
            if v <= 0.04045 { v / 12.92 } else { ((v + 0.055) / 1.055).powf(2.4) }
        });
        0.2126 * r + 0.7152 * g + 0.0722 * b
    };
    let (a, b) = (lum(a), lum(b));
    (a.max(b) + 0.05) / (a.min(b) + 0.05)
}

/// Its lightness moved away from `bg` until the contrast is `min`.
fn readable(mut l: f64, c: f64, h: f64, bg: Rgb, min: f64, dark: bool) -> Rgb {
    let mut v = oklch(l, c, h);
    while contrast(v, bg) < min && l > 0.0 && l < 1.0 {
        l = (l + if dark { 0.01 } else { -0.01 }).clamp(0.0, 1.0);
        v = oklch(l, c, h);
    }
    v
}

/// What a theme generates.
#[derive(Clone, Debug, Default, PartialEq)]
pub struct Generated {
    /// Color by its token's name, without `pmd-c-`.
    pub tokens: BTreeMap<&'static str, Rgb>,
    /// The toolbars' color fade, left to right, with two or three seeds.
    pub wash: Vec<Rgb>,
}

/// A theme's colors for light or dark; None for the built-in colors.
pub fn generate(t: &Theme, dark: bool) -> Option<Generated> {
    let base = t.colors.first()?;
    let mut out = Generated::default();
    let strength = |s: &Seed| if s.c < GREY { 0.0 } else { t.intensity.clamp(0.0, 1.0) * s.c.clamp(0.0, 1.0) };
    let shift = if dark { 0.06 } else { 0.12 };
    let surface = |s: &Surface, m: f64, seed: &Seed| {
        let deep = seed.deepening();
        oklch(s.1 + s.2 * m - shift * deep * m, s.3 * m * (1.0 + 0.4 * deep), seed.h)
    };
    let surfaces = if dark { &DARK_SURFACES } else { &LIGHT_SURFACES };
    let m = strength(base);
    for s in surfaces {
        out.tokens.insert(s.0, surface(s, m, base));
    }
    for (name, l, c, on, min) in if dark { &DARK_TEXT } else { &LIGHT_TEXT } {
        out.tokens.insert(name, readable(*l, c * m, base.h, out.tokens[on], *min, dark));
    }
    let seed = t.colors.get(1).unwrap_or(base);
    if seed.c >= GREY {
        let (h, c, bg) = (seed.h, 0.1 + 0.09 * seed.c.clamp(0.0, 1.0), out.tokens["bg"]);
        let white = [255; 3];
        if dark {
            let l = (0.72 - 0.3 * seed.deepening()).clamp(0.62, 0.84);
            let accent = readable(l, c, h, bg, 4.5, true);
            let hover = oklch(l + 0.06, c, h);
            out.tokens.extend([
                ("accent", accent),
                ("accent-hover", hover),
                ("text-on-accent", if contrast(white, accent) >= 4.5 { white } else { [0x11; 3] }),
                ("focus", hover),
                ("drop", accent),
                ("drop-soft", oklch(0.3, 0.05, h)),
                ("drop-mid", oklch(0.37, 0.07, h)),
            ]);
        } else {
            let mut l = (0.56 - 0.385 * seed.deepening()).clamp(0.36, 0.62);
            let mut accent = oklch(l, c, h);
            while contrast(white, accent) < 4.5 && l > 0.2 {
                l -= 0.01;
                accent = oklch(l, c, h);
            }
            out.tokens.extend([
                ("accent", accent),
                ("accent-hover", oklch(l - 0.06, c, h)),
                ("text-on-accent", white),
                ("focus", readable(l + 0.1, c * 0.9, h, bg, 3.0, false)),
                ("drop", accent),
                ("drop-soft", oklch(0.95, 0.03, h)),
                ("drop-mid", oklch(0.9, 0.055, h)),
            ]);
        }
    }
    if t.colors.len() > 1 {
        let s = surfaces.iter().find(|s| s.0 == "surface")?;
        out.wash = t.colors.iter().map(|c| surface(s, strength(c), c)).collect();
    }
    Some(out)
}

/// The color a "+" adds after `prev`: a step round the hue wheel.
pub fn linked(prev: Seed) -> Seed {
    Seed { h: (prev.h + 35.0).rem_euclid(360.0), ..prev }
}

/// Move color `i` to this hue and vividness. The first carries the others
/// with it.
pub fn move_color(colors: &mut [Seed], i: usize, h: f64, c: f64) {
    let Some(from) = colors.get(i).copied() else { return };
    let (h, c) = (h.rem_euclid(360.0), c.clamp(0.0, 1.0));
    if i == 0 {
        for s in &mut colors[1..] {
            s.h = (s.h + h - from.h).rem_euclid(360.0);
            s.c = (s.c + c - from.c).clamp(0.0, 1.0);
        }
    }
    colors[i].h = h;
    colors[i].c = c;
}

const HUES: [(&str, f64); 9] = [("Red", 25.0), ("Orange", 55.0), ("Yellow", 100.0), ("Green", 157.0), ("Teal", 190.0), ("Blue", 255.0), ("Indigo", 280.0), ("Purple", 310.0), ("Pink", 350.0)];

pub const PAGES: [&str; 5] = ["Vivid", "Pairs", "Trios", "Soft", "Muted"];

/// A page's nine presets, each with its name.
pub fn presets(page: usize) -> Vec<(String, Vec<Seed>)> {
    let singles = |c: f64| HUES.iter().map(|(n, h)| (n.to_string(), vec![Seed::new(*h, c)])).collect::<Vec<_>>();
    let runs = |size: usize| {
        (0..HUES.len())
            .map(|i| {
                let run: Vec<_> = (0..size).map(|k| HUES[(i + k) % HUES.len()]).collect();
                let names: Vec<_> = run.iter().map(|r| r.0).collect();
                (format!("{} and {}", names[..size - 1].join(", "), names[size - 1]), run.iter().map(|r| Seed::new(r.1, 1.0)).collect())
            })
            .collect::<Vec<_>>()
    };
    match page {
        0 => singles(1.0),
        1 => runs(2),
        2 => runs(3),
        3 => singles(0.55),
        _ => {
            let mut v = singles(0.3);
            v.truncate(8);
            v.push(("Grey".into(), vec![Seed::new(0.0, 0.0)]));
            v
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn hex(c: Rgb) -> String {
        format!("#{:02x}{:02x}{:02x}", c[0], c[1], c[2])
    }

    #[test]
    fn text_reads_on_every_theme() {
        for page in 0..PAGES.len() {
            for (name, colors) in presets(page) {
                for depth in [PALE, STANDARD, DEEP] {
                    let colors: Vec<_> = colors.iter().map(|c| c.with_depth(depth)).collect();
                    for dark in [false, true] {
                        let g = generate(&Theme { colors: colors.clone(), intensity: 1.0, grain: 0.0 }, dark).unwrap();
                        for (t, _, _, on, min) in if dark { DARK_TEXT } else { LIGHT_TEXT } {
                            let c = g.tokens[t];
                            assert!(contrast(c, g.tokens[on]) >= min || c == [0; 3] || c == [255; 3], "{name} {t} dark={dark}");
                        }
                        if let Some(a) = g.tokens.get("accent") {
                            assert!(contrast(g.tokens["text-on-accent"], *a) >= 4.4);
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn no_strength_is_no_tint_and_no_colors_is_no_theme() {
        assert!(generate(&Theme::default(), false).is_none());
        let g = generate(&Theme { colors: vec![Seed::new(255.0, 1.0)], intensity: 0.0, grain: 0.0 }, false).unwrap();
        assert_eq!(hex(g.tokens["bg"]), "#ffffff");
        let [r, gr, b] = g.tokens["surface"];
        assert!(r == gr && gr == b);
        assert!(g.wash.is_empty());
    }

    #[test]
    fn moving_the_first_color_carries_the_rest() {
        let mut c = vec![Seed::new(350.0, 1.0), Seed::new(20.0, 0.5)];
        move_color(&mut c, 0, 10.0, 0.8);
        assert_eq!((c[0].h, c[1].h), (10.0, 40.0));
        assert!((c[1].c - 0.3).abs() < 1e-9);
        move_color(&mut c, 1, 100.0, 1.0);
        assert_eq!(c[0].h, 10.0);
    }

    #[test]
    fn a_stored_theme_is_cleaned() {
        let t: Theme = serde_json::from_str(r#"{"colors":[{"h":400,"c":3},{"h":10,"c":0.5,"l":0.72},{"h":1,"c":1},{"h":2,"c":1}],"intensity":9}"#).unwrap();
        let t = t.clean();
        assert_eq!(t.colors.len(), 3);
        assert_eq!((t.colors[0].h, t.colors[0].c, t.colors[1].l), (40.0, 1.0, None));
        assert_eq!((t.intensity, t.grain), (1.0, 0.0));
    }

    /// Values printed by `app-theme.ts` itself.
    #[test]
    fn same_colors_as_the_electron_app() {
        for (json, dark, want) in include_str!("../tests/app_theme.txt").lines().map(|l| {
            let mut p = l.split('\t');
            (p.next().unwrap(), p.next() == Some("dark"), p.next().unwrap())
        }) {
            let t: Theme = serde_json::from_str(json).unwrap();
            let g = generate(&t, dark).unwrap();
            let want: BTreeMap<String, String> = serde_json::from_str(want).unwrap();
            for (k, v) in &want {
                if k == "wash" {
                    assert_eq!(&g.wash.iter().map(|c| hex(*c)).collect::<Vec<_>>().join(" "), v, "{json} {k}");
                } else {
                    assert_eq!(&hex(g.tokens[k.as_str()]), v, "{json} dark={dark} {k}");
                }
            }
        }
    }
}
