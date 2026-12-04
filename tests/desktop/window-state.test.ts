/**
 * Where a new editor window opens: the saved place when it is still on a
 * connected display, else centered on the primary display; further windows
 * beside the focused one. Global screen coordinates, as Electron uses.
 */
import { describe, it, expect } from 'vitest';
import {
  cascadeFrom,
  centeredIn,
  clampToArea,
  firstWindowPlacement,
  normalRectOnActualDisplay,
  parseWindowState,
  DEFAULT_WINDOW_SIZE,
} from '../../apps/desktop/src/window-state';

// The reported setup: a 27" external monitor as the main display, the
// laptop screen to its left as the secondary one.
const external = { x: 0, y: 25, width: 2560, height: 1415 };
const laptop = { x: -1512, y: 300, width: 1512, height: 920 };
const both = [external, laptop];

const saved = (r: Partial<ReturnType<typeof base>> = {}) => ({ ...base(), ...r });
function base() {
  return { x: 300, y: 125, width: 1400, height: 900, maximized: false, fullScreen: false };
}

describe('parseWindowState', () => {
  it('reads a saved state and rounds it', () => {
    expect(parseWindowState({ x: 10.4, y: 20.6, width: 800, height: 600, maximized: true })).toEqual({
      x: 10,
      y: 21,
      width: 800,
      height: 600,
      maximized: true,
      fullScreen: false,
    });
  });
  it('rejects anything that is not one', () => {
    for (const raw of [null, 'x', 42, {}, { x: 1, y: 2, width: 0, height: 5 }, { x: '1', y: 2, width: 3, height: 4 }, { x: NaN, y: 0, width: 3, height: 4 }]) {
      expect(parseWindowState(raw)).toBeNull();
    }
  });
});

describe('firstWindowPlacement', () => {
  it('restores the saved place on the external main display', () => {
    const p = firstWindowPlacement(saved(), both, external);
    expect(p).toEqual({ bounds: { x: 300, y: 125, width: 1400, height: 900 }, maximized: false, fullScreen: false, restored: true });
  });

  it('restores a window last used on the laptop screen there, not on the main display', () => {
    const p = firstWindowPlacement(saved({ x: -1400, y: 320, width: 1200, height: 800 }), both, external);
    expect(p.restored).toBe(true);
    expect(p.bounds).toEqual({ x: -1400, y: 320, width: 1200, height: 800 });
  });

  it('keeps maximized and full-screen state', () => {
    expect(firstWindowPlacement(saved({ maximized: true }), both, external).maximized).toBe(true);
    expect(firstWindowPlacement(saved({ fullScreen: true }), both, external).fullScreen).toBe(true);
  });

  it('saved bounds off-screen (the monitor was unplugged): centered on the primary display instead', () => {
    // Last used on the external monitor, which is gone: only the laptop is left,
    // now primary at the origin.
    const laptopAlone = { x: 0, y: 25, width: 1512, height: 920 };
    const p = firstWindowPlacement(saved({ x: 2000, y: 200, width: 1400, height: 900, maximized: true }), [laptopAlone], laptopAlone);
    expect(p.restored).toBe(false);
    expect(p.maximized).toBe(false);
    expect(p.bounds).toEqual(centeredIn(laptopAlone, DEFAULT_WINDOW_SIZE));
    // Fitted to the smaller screen.
    expect(p.bounds.width).toBeLessThanOrEqual(1512);
    expect(p.bounds.height).toBeLessThanOrEqual(920);
  });

  it('mostly off-screen (less than half on any display): falls back too', () => {
    // 1400 wide, only 300 px of it on the external display.
    const p = firstWindowPlacement(saved({ x: 2260, y: 125 }), [external], external);
    expect(p.restored).toBe(false);
  });

  it('mostly on a display: restored, pulled fully onto it', () => {
    // 1400 wide, 1100 px on the external display: moved left to fit.
    const p = firstWindowPlacement(saved({ x: 1460, y: 125 }), [external], external);
    expect(p.restored).toBe(true);
    expect(p.bounds).toEqual({ x: 1160, y: 125, width: 1400, height: 900 });
  });

  it('a saved size bigger than the display (resolution lowered) is shrunk to its work area', () => {
    const small = { x: 0, y: 25, width: 1280, height: 775 };
    const p = firstWindowPlacement(saved({ x: 0, y: 25, width: 2560, height: 1415 }), [small], small);
    expect(p.restored).toBe(true);
    expect(p.bounds).toEqual(small);
  });

  it('nothing saved (first run): centered on the primary display', () => {
    const p = firstWindowPlacement(null, both, external);
    expect(p).toEqual({ bounds: centeredIn(external), maximized: false, fullScreen: false, restored: false });
    expect(p.bounds).toEqual({ x: 580, y: 283, width: 1400, height: 900 });
  });

  it('a tiny saved window is grown to a usable size', () => {
    const p = firstWindowPlacement(saved({ width: 20, height: 10 }), [external], external);
    expect(p.bounds.width).toBe(400);
    expect(p.bounds.height).toBe(300);
  });
});

describe('cascadeFrom', () => {
  it('opens beside the focused window, offset 24 px, on the same display', () => {
    expect(cascadeFrom({ x: 300, y: 125, width: 1400, height: 900 }, external)).toEqual({ x: 324, y: 149, width: 1400, height: 900 });
    // On the laptop screen (negative x): stays there.
    expect(cascadeFrom({ x: -1400, y: 320, width: 1200, height: 800 }, laptop)).toEqual({ x: -1376, y: 344, width: 1200, height: 800 });
  });

  it('starts again at the top-left when the offset would run off the edge', () => {
    const r = cascadeFrom({ x: 1150, y: 520, width: 1400, height: 900 }, external);
    expect(r).toEqual({ x: 0, y: 25, width: 1400, height: 900 });
  });
});

describe('clampToArea', () => {
  it('moves a rect hanging off an edge back in', () => {
    expect(clampToArea({ x: -50, y: 0, width: 500, height: 400 }, external)).toEqual({ x: 0, y: 25, width: 500, height: 400 });
  });
});

describe('normalRectOnActualDisplay', () => {
  it('keeps the normal rectangle when the window is still on its display', () => {
    const normal = { x: 300, y: 125, width: 1400, height: 900 };
    expect(normalRectOnActualDisplay(normal, external, external)).toEqual(normal);
  });

  it('moves it onto the display a full-screen window is on', () => {
    // Saved on the laptop, but full screen on the external monitor.
    const normal = { x: -1500, y: 300, width: 1400, height: 870 };
    const r = normalRectOnActualDisplay(normal, laptop, external);
    expect(r).toEqual(centeredIn(external, normal));
    expect(firstWindowPlacement({ ...r, maximized: false, fullScreen: true }, both, external).bounds).toEqual(r);
  });
});
