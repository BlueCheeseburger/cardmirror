/**
 * One color per person, from their pairing code; never red; a partner's color
 * is checked before it is drawn (fork, 2026-12-07).
 */
import { describe, it, expect } from 'vitest';
import { colorForPairingCode, displayColor, hslHue, isRedHue, peerColor, withAlpha } from '../../src/editor/collab/user-color.js';

const codes = Array.from({ length: 2000 }, (_, i) => `cmk1.${(i * 2654435761 >>> 0).toString(36)}x${i}`);

describe('colorForPairingCode', () => {
  it('the same code gives the same color everywhere; spaces around it do not matter', () => {
    const c = 'cmk1.-Uf0zbzjkb5xrJcQmb-TUZjHOGDUjDEBfNUrtmZjKxc';
    expect(colorForPairingCode(c)).toBe(colorForPairingCode(`  ${c} `));
    expect(colorForPairingCode(c)).toMatch(/^hsl\(\d+, 70%, 45%\)$/);
  });
  it('a regenerated code (a different one) usually gives a different color; case matters', () => {
    const colors = new Set(codes.slice(0, 50).map((c) => colorForPairingCode(c)));
    expect(colors.size).toBeGreaterThan(40);
    expect(colorForPairingCode('cmk1.abc')).not.toBe(colorForPairingCode('cmk1.ABC'));
  });
  it('no code, no color', () => {
    expect(colorForPairingCode('')).toBeNull();
    expect(colorForPairingCode(null)).toBeNull();
  });
  it('never red, over thousands of codes and peer ids', () => {
    for (const c of codes) {
      expect(isRedHue(hslHue(colorForPairingCode(c)!)!), c).toBe(false);
      expect(isRedHue(hslHue(peerColor(c))!), c).toBe(false);
    }
  });
});

describe('displayColor (a color a partner sent)', () => {
  it('kept when it is a plain hsl color that is not red', () => {
    expect(displayColor('hsl(200, 70%, 45%)', 'p1')).toBe('hsl(200, 70%, 45%)');
  });
  it('red (an upstream peer-id color can be) is replaced by the non-red peer color', () => {
    expect(displayColor('hsl(0, 70%, 45%)', 'p1')).toBe(peerColor('p1'));
    expect(displayColor('hsl(350, 70%, 45%)', 'p1')).toBe(peerColor('p1'));
  });
  it('anything that is not a plain hsl color is replaced (it goes into a style attribute)', () => {
    for (const bad of ['red', '#ff0000', 'hsl(200, 70%, 45%); background:url(x)', '', 42, null, undefined]) {
      expect(displayColor(bad, 'p1')).toBe(peerColor('p1'));
    }
  });
  it('withAlpha makes a selection tint', () => {
    expect(withAlpha('hsl(200, 70%, 45%)', 0.22)).toBe('hsla(200, 70%, 45%, 0.22)');
  });
});
