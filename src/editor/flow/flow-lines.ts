/**
 * The colors of the lines between flow cells. The columns are tinted with the
 * user's own aff and neg colors over whatever the theme's background is, so no
 * fixed line color reads on all of them. Each line starts as the tint it is
 * drawn on and moves toward black or white, whichever gets there in fewer
 * steps, until it stands out enough.
 */

import { contrastRatio } from '../app-theme.js';

/** How much of a side's color is mixed into the background (flow.css). */
const CELL_TINT = 0.14;
const HEAD_TINT = 0.32;

/** The contrast each line needs against what it is drawn on. The lines between
 *  columns are the stronger ones; rows are lighter so text stays in front. */
export const ROW_LINE_CONTRAST = 1.5;
export const COL_LINE_CONTRAST = 2;

const STEPS = 50;

export interface FlowLineColors {
  /** Between rows, in an aff and in a neg column. */
  affRow: string;
  negRow: string;
  /** Between columns: readable on both tints, since each side of it differs. */
  col: string;
  /** Between the column headings, which are tinted more. */
  head: string;
}

function rgb(hex: string): [number, number, number] {
  return [1, 3, 5].map((i) => parseInt(hex.slice(i, i + 2), 16)) as [number, number, number];
}

/** `amount` of `color` mixed into `base`, as CSS color-mix(in srgb) does. */
export function mixHex(color: string, base: string, amount: number): string {
  const a = rgb(color);
  const b = rgb(base);
  return `#${a.map((v, i) => Math.round(v * amount + b[i]! * (1 - amount)).toString(16).padStart(2, '0')).join('')}`;
}

/** `#rgb`, `#rrggbb` or `rgb(r, g, b)` as `#rrggbb`; null for anything else. */
export function toHex(color: string): string | null {
  const c = color.trim().toLowerCase();
  if (/^#[0-9a-f]{6}$/.test(c)) return c;
  const short = /^#([0-9a-f])([0-9a-f])([0-9a-f])$/.exec(c);
  if (short) return `#${short.slice(1).map((d) => d + d).join('')}`;
  const fn = /^rgb\(\s*(\d+)[,\s]+(\d+)[,\s]+(\d+)\s*\)$/.exec(c);
  if (fn) return `#${fn.slice(1).map((d) => Math.min(255, Number(d)).toString(16).padStart(2, '0')).join('')}`;
  return null;
}

/** The line color nearest `on[0]` that reaches `min` contrast with every
 *  color in `on`. Black or white always reaches the two ratios used here. */
export function lineOn(on: readonly string[], min: number): string {
  const worst = (line: string): number => Math.min(...on.map((bg) => contrastRatio(line, bg)));
  let best = on[0]!;
  for (let i = 1; i <= STEPS; i++) {
    for (const end of ['#ffffff', '#000000']) {
      const line = mixHex(end, on[0]!, i / STEPS);
      if (worst(line) >= min) return line;
      if (worst(line) > worst(best)) best = line;
    }
  }
  return best;
}

/** The line colors for a flow with these colors; null when one can't be read. */
export function flowLineColors(aff: string, neg: string, bg: string): FlowLineColors | null {
  const [a, n, b] = [toHex(aff), toHex(neg), toHex(bg)];
  if (!a || !n || !b) return null;
  const affCell = mixHex(a, b, CELL_TINT);
  const negCell = mixHex(n, b, CELL_TINT);
  return {
    affRow: lineOn([affCell], ROW_LINE_CONTRAST),
    negRow: lineOn([negCell], ROW_LINE_CONTRAST),
    col: lineOn([affCell, negCell], COL_LINE_CONTRAST),
    head: lineOn([mixHex(a, b, HEAD_TINT), mixHex(n, b, HEAD_TINT)], COL_LINE_CONTRAST),
  };
}
