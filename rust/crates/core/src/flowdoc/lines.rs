//! The colors of the lines between flow cells (`flow-lines.ts`). The columns
//! are tinted with the user's own aff and neg colors over whatever the
//! theme's background is, so no fixed line color reads on all of them. Each
//! line starts as the tint it is drawn on and moves toward black or white,
//! whichever gets there in fewer steps, until it stands out enough.

use crate::app_theme::contrast;

pub type Rgb = [u8; 3];

/// How much of a side's color is mixed into the background.
pub const CELL_TINT: f64 = 0.14;
pub const HEAD_TINT: f64 = 0.32;
const ROW_CONTRAST: f64 = 1.5;
const COL_CONTRAST: f64 = 2.0;
const STEPS: u32 = 50;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Lines {
    /// Between rows, in an aff and in a neg column.
    pub aff_row: Rgb,
    pub neg_row: Rgb,
    /// Between columns: readable on both tints.
    pub col: Rgb,
    /// Between the column headings, which are tinted more.
    pub head: Rgb,
}

fn mix(a: Rgb, b: Rgb, amount: f64) -> Rgb {
    std::array::from_fn(|i| (a[i] as f64 * amount + b[i] as f64 * (1.0 - amount)).round() as u8)
}

/// The line color nearest `on[0]` that reaches `min` contrast with every
/// color in `on`.
fn line_on(on: &[Rgb], min: f64) -> Rgb {
    let worst = |l: Rgb| on.iter().map(|b| contrast(l, *b)).fold(f64::INFINITY, f64::min);
    let mut best = on[0];
    for i in 1..=STEPS {
        for end in [[255; 3], [0; 3]] {
            let l = mix(end, on[0], i as f64 / STEPS as f64);
            if worst(l) >= min {
                return l;
            }
            if worst(l) > worst(best) {
                best = l;
            }
        }
    }
    best
}

pub fn line_colors(aff: Rgb, neg: Rgb, bg: Rgb) -> Lines {
    let (a, n) = (mix(aff, bg, CELL_TINT), mix(neg, bg, CELL_TINT));
    Lines {
        aff_row: line_on(&[a], ROW_CONTRAST),
        neg_row: line_on(&[n], ROW_CONTRAST),
        col: line_on(&[a, n], COL_CONTRAST),
        head: line_on(&[mix(aff, bg, HEAD_TINT), mix(neg, bg, HEAD_TINT)], COL_CONTRAST),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lines_read_on_any_colors() {
        for (aff, neg) in [([0x25, 0x63, 0xeb], [0x16, 0xa3, 0x4a]), ([0xff, 0xff, 0], [0, 0, 0]), ([0xff; 3], [0xff, 0, 0])] {
            for bg in [[255; 3], [0x1e; 3], [0x80; 3], [0; 3]] {
                let l = line_colors(aff, neg, bg);
                let (a, n) = (mix(aff, bg, CELL_TINT), mix(neg, bg, CELL_TINT));
                assert!(contrast(l.aff_row, a) >= 1.5 && contrast(l.neg_row, n) >= 1.5, "{l:?}");
                assert!(contrast(l.col, a) >= 2.0 && contrast(l.col, n) >= 2.0, "{l:?}");
            }
        }
    }
}
