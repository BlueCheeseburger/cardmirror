import { describe, expect, it } from 'vitest';
import { contrastRatio } from '../../src/editor/app-theme.js';
import { COL_LINE_CONTRAST, ROW_LINE_CONTRAST, flowLineColors, mixHex, toHex } from '../../src/editor/flow/flow-lines.js';

const COLORS = ['#2563eb', '#16a34a', '#000000', '#ffffff', '#ffff00', '#ff0000', '#808080', '#7f00ff', '#00ffff'];
const BACKGROUNDS = ['#1a1a1a', '#ffffff', '#000000', '#777777', '#3b2f5c', '#f3e9d2'];

describe('flow cell lines', () => {
  it('stand out on any pair of colors, on any background', () => {
    for (const bg of BACKGROUNDS) {
      for (const aff of COLORS) {
        for (const neg of COLORS) {
          const l = flowLineColors(aff, neg, bg)!;
          const a = mixHex(aff, bg, 0.14);
          const n = mixHex(neg, bg, 0.14);
          const at = `${aff} ${neg} on ${bg}`;
          expect(contrastRatio(l.affRow, a), at).toBeGreaterThanOrEqual(ROW_LINE_CONTRAST);
          expect(contrastRatio(l.negRow, n), at).toBeGreaterThanOrEqual(ROW_LINE_CONTRAST);
          expect(contrastRatio(l.col, a), at).toBeGreaterThanOrEqual(COL_LINE_CONTRAST);
          expect(contrastRatio(l.col, n), at).toBeGreaterThanOrEqual(COL_LINE_CONTRAST);
          expect(contrastRatio(l.head, mixHex(aff, bg, 0.32)), at).toBeGreaterThanOrEqual(COL_LINE_CONTRAST);
          expect(contrastRatio(l.head, mixHex(neg, bg, 0.32)), at).toBeGreaterThanOrEqual(COL_LINE_CONTRAST);
        }
      }
    }
  });

  it('stay soft: no stronger than they need to be', () => {
    const l = flowLineColors('#2563eb', '#16a34a', '#1a1a1a')!;
    expect(contrastRatio(l.negRow, mixHex('#16a34a', '#1a1a1a', 0.14))).toBeLessThan(ROW_LINE_CONTRAST + 0.15);
  });

  it('reads the forms a theme color comes in, and gives up on others', () => {
    expect(toHex(' #FFF ')).toBe('#ffffff');
    expect(toHex('rgb(26, 26, 26)')).toBe('#1a1a1a');
    expect(flowLineColors('#2563eb', '#16a34a', '')).toBeNull();
  });
});
