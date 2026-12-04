/**
 * Where a new editor window opens (fork, 2026-12-04).
 *
 * A BrowserWindow made with only a width and height lets the OS place it.
 * macOS puts it on whichever screen is active at that moment, so with an
 * external monitor as the main display, CardMirror reopened on the laptop
 * screen after a relaunch. Now, like Word and VS Code:
 *
 *  - The first window comes back where the app was last used: its saved
 *    bounds (and maximized / full-screen state), if that rectangle still
 *    mostly lies on a connected display. Otherwise it is centered on the
 *    primary display (the "Main display" in System Settings).
 *  - Further windows open on the same display as the focused one, offset
 *    a little from it.
 *
 * Pure: main.ts reads and writes the state file and hands in the displays'
 * work areas; tests check the geometry. Coordinates are global screen
 * coordinates, as Electron's `screen` and `getBounds` use.
 */
export interface Rect {
  x: number;
  y: number;
  width: number;
  height: number;
}

/** What is saved (window-state.json in userData). */
export interface SavedWindowState extends Rect {
  maximized: boolean;
  fullScreen: boolean;
}

/** The size a window gets when nothing better is known. */
export const DEFAULT_WINDOW_SIZE = { width: 1400, height: 900 };
/** How far a further window is offset from the focused one. */
export const CASCADE_OFFSET = 24;
/** At least this share of a saved window must lie on one display (or,
 *  for a window bigger than the display, of the display it covers). */
export const MIN_VISIBLE_SHARE = 0.5;
/** Smallest size restored (a saved 10×10 window is a mistake, not a choice). */
export const MIN_RESTORED_SIZE = { width: 400, height: 300 };

const isNum = (n: unknown): n is number => typeof n === 'number' && Number.isFinite(n);

/** The saved state, or null when the file's contents aren't one. */
export function parseWindowState(raw: unknown): SavedWindowState | null {
  if (!raw || typeof raw !== 'object') return null;
  const r = raw as Record<string, unknown>;
  if (!isNum(r['x']) || !isNum(r['y']) || !isNum(r['width']) || !isNum(r['height'])) return null;
  if (r['width'] <= 0 || r['height'] <= 0) return null;
  return {
    x: Math.round(r['x']),
    y: Math.round(r['y']),
    width: Math.round(r['width']),
    height: Math.round(r['height']),
    maximized: r['maximized'] === true,
    fullScreen: r['fullScreen'] === true,
  };
}

function overlapArea(a: Rect, b: Rect): number {
  const w = Math.min(a.x + a.width, b.x + b.width) - Math.max(a.x, b.x);
  const h = Math.min(a.y + a.height, b.y + b.height) - Math.max(a.y, b.y);
  return w > 0 && h > 0 ? w * h : 0;
}

/** Fit `rect` inside `area`: shrink it to the area if it is bigger, then
 *  move it in so no edge hangs off. */
export function clampToArea(rect: Rect, area: Rect): Rect {
  const width = Math.min(rect.width, area.width);
  const height = Math.min(rect.height, area.height);
  const x = Math.min(Math.max(rect.x, area.x), area.x + area.width - width);
  const y = Math.min(Math.max(rect.y, area.y), area.y + area.height - height);
  return { x, y, width, height };
}

/** `size` (clamped to the area) centered in `area`. */
export function centeredIn(area: Rect, size: { width: number; height: number } = DEFAULT_WINDOW_SIZE): Rect {
  const width = Math.min(size.width, area.width);
  const height = Math.min(size.height, area.height);
  return {
    x: area.x + Math.round((area.width - width) / 2),
    y: area.y + Math.round((area.height - height) / 2),
    width,
    height,
  };
}

export interface FirstWindowPlacement {
  bounds: Rect;
  maximized: boolean;
  fullScreen: boolean;
  /** Whether the saved state was used (false: the fallback). */
  restored: boolean;
}

/**
 * The first window's bounds. The saved rectangle is used if at least half
 * of it lies on one display's work area, or, when it is bigger than that
 * work area (the resolution was lowered), if it covers at least half of
 * it; it is then fitted inside that work area. Otherwise (a monitor was
 * unplugged, or the window was mostly off screen): the default size
 * centered on the primary display, not maximized.
 */
export function firstWindowPlacement(
  saved: SavedWindowState | null,
  workAreas: readonly Rect[],
  primaryWorkArea: Rect,
): FirstWindowPlacement {
  if (saved) {
    const size = saved.width * saved.height;
    let best: Rect | null = null;
    let bestShare = 0;
    for (const area of workAreas) {
      const room = Math.min(size, area.width * area.height);
      const share = room > 0 ? overlapArea(saved, area) / room : 0;
      if (share > bestShare) {
        bestShare = share;
        best = area;
      }
    }
    if (best && bestShare >= MIN_VISIBLE_SHARE) {
      const sized = {
        ...saved,
        width: Math.max(saved.width, Math.min(MIN_RESTORED_SIZE.width, best.width)),
        height: Math.max(saved.height, Math.min(MIN_RESTORED_SIZE.height, best.height)),
      };
      return {
        bounds: clampToArea(sized, best),
        maximized: saved.maximized,
        fullScreen: saved.fullScreen,
        restored: true,
      };
    }
  }
  return { bounds: centeredIn(primaryWorkArea), maximized: false, fullScreen: false, restored: false };
}

/**
 * A further window: the focused window's (normal) bounds, offset down and
 * right, kept inside the work area of the display it is on. When the
 * offset would push it off the bottom or right edge, it starts again at
 * the work area's top-left corner.
 */
export function cascadeFrom(focused: Rect, workArea: Rect, offset = CASCADE_OFFSET): Rect {
  const width = Math.min(focused.width, workArea.width);
  const height = Math.min(focused.height, workArea.height);
  let x = focused.x + offset;
  let y = focused.y + offset;
  if (x + width > workArea.x + workArea.width) x = workArea.x;
  if (y + height > workArea.y + workArea.height) y = workArea.y;
  return clampToArea({ x, y, width, height }, workArea);
}

/**
 * The rectangle to save for a full-screen or maximized window. `normal` is
 * where it returns to when it leaves that state, `actual` where it is now.
 * When the two are on different displays (it was moved to another screen,
 * or macOS reported a stale normal rectangle), the normal size is centered
 * on the display it is actually on, so a relaunch opens it there.
 */
export function normalRectOnActualDisplay(normal: Rect, normalArea: Rect, actualArea: Rect): Rect {
  const same =
    normalArea.x === actualArea.x &&
    normalArea.y === actualArea.y &&
    normalArea.width === actualArea.width &&
    normalArea.height === actualArea.height;
  return same ? normal : centeredIn(actualArea, normal);
}
