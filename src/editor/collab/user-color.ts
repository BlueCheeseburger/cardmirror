/**
 * One color per person (fork, 2026-12-07).
 *
 * A person's color comes from their pairing code (Settings → Collaboration →
 * Your pairing code): the same code gives the same color on every machine, so
 * the swatch beside a recipient's name, their dot in a co-editing session and
 * their caret all match, and it changes only when they regenerate their code.
 * Without a code (a web guest, or collaboration never set up), the color comes
 * from the session's peer id, as before.
 *
 * Never red: red reads as an error or a warning. Hues from 335° round to 28°
 * are left out, and the rest of the wheel is spread over what's left. A color
 * sent by a partner is checked too: one that isn't a plain `hsl(…)` color
 * (it goes into a style attribute) or that is red is replaced by the peer-id
 * color. Upstream CardMirror sends its own peer-id color, which can be red.
 *
 * Pure, DOM-free.
 */

/** The hues left out, as [from, to): 335° … 360° and 0° … 28°. */
export const RED_FROM = 335;
export const RED_TO = 28;
const SPAN = RED_FROM - RED_TO; // 307 usable degrees

/** FNV-1a, 32-bit: quick and stable; the color isn't a secret. */
function hash32(s: string): number {
  let h = 0x811c9dc5;
  for (let i = 0; i < s.length; i++) {
    h ^= s.charCodeAt(i);
    h = Math.imul(h, 0x01000193) >>> 0;
  }
  return h >>> 0;
}

function hsl(hue: number): string {
  return `hsl(${hue}, 70%, 45%)`;
}

/** Whether a hue (degrees) is in the red band. */
export function isRedHue(hue: number): boolean {
  const h = ((hue % 360) + 360) % 360;
  return h >= RED_FROM || h < RED_TO;
}

/** The color for a pairing code: trimmed, inner spaces dropped (as codes are
 *  stored), case kept. Null for an empty code. */
export function colorForPairingCode(code: string | null | undefined): string | null {
  const c = (code ?? '').trim().replace(/\s+/g, '');
  if (!c) return null;
  return hsl(RED_TO + (hash32(c) % SPAN));
}

/** The color for a session peer id: the fallback when there's no pairing code.
 *  Readable on light and dark themes; never red. */
export function peerColor(peerId: string): string {
  return hsl(RED_TO + (hash32(`peer:${peerId}`) % SPAN));
}

/** The hue of a plain `hsl(h, s%, l%)` color, or null for anything else. */
export function hslHue(color: string): number | null {
  const m = /^hsl\(\s*(\d{1,3}(?:\.\d+)?)\s*,\s*\d{1,3}(?:\.\d+)?%\s*,\s*\d{1,3}(?:\.\d+)?%\s*\)$/u.exec(color.trim());
  if (!m) return null;
  const hue = Number(m[1]);
  return Number.isFinite(hue) && hue <= 360 ? hue : null;
}

/** The color to draw for a partner: the one they sent, when it is a plain hsl
 *  color that isn't red; otherwise their peer-id color. */
export function displayColor(sent: unknown, peerId: string): string {
  if (typeof sent === 'string') {
    const hue = hslHue(sent);
    if (hue !== null && !isRedHue(hue)) return sent.trim();
  }
  return peerColor(peerId);
}

/** `hsl(h, s%, l%)` → `hsla(h, s%, l%, a)`, for a selection tint. */
export function withAlpha(color: string, alpha: number): string {
  return color.replace(/^hsl\((.*)\)$/u, `hsla($1, ${alpha})`);
}
