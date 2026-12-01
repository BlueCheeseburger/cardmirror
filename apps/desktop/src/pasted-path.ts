/**
 * A file path pasted into Search Everything (fork, 2026-12-01): turn the
 * text into the file it names. Hidden feature: paste a path, press Enter,
 * the file opens.
 *
 * Accepted:
 *   - a full path: `/Users/me/Dropbox/Neg/1NC.docx`, `C:\Users\me\…\1NC.docx`,
 *     `\\server\share\1NC.docx`, `~/Dropbox/Neg/1NC.docx`;
 *   - a Dropbox path, relative to the Dropbox folder, as **Copy Dropbox file
 *     path** writes it: `/Neg/1NC.docx` (either slash, leading slash optional);
 *   - either one wrapped in '…' or "…" (or curly quotes).
 *
 * Pure: the platform, home folder and Dropbox roots are injected, so the
 * rules are unit testable for every platform from any host. The renderer has
 * its own copy of `unquotePastedPath` / `looksLikePastedPath`
 * (src/editor/pasted-path.ts): this package compiles on its own and can't
 * import from src/.
 */
import * as path from 'node:path';

/** Files the editor opens. */
export const OPENABLE_EXT = /\.(cmir|docx|cmir-journal)$/iu;

const QUOTE_PAIRS: Array<[string, string]> = [
  ['"', '"'],
  ["'", "'"],
  ['\u201C', '\u201D'],
  ['\u2018', '\u2019'],
];

/** Trim, then drop one pair of matching quotes around the whole text. */
export function unquotePastedPath(text: string): string {
  let s = text.trim();
  for (const [open, close] of QUOTE_PAIRS) {
    if (s.length >= 2 && s.startsWith(open) && s.endsWith(close)) {
      s = s.slice(open.length, s.length - close.length).trim();
      break;
    }
  }
  return s;
}

export interface PastedPathEnv {
  platform: NodeJS.Platform;
  home: string;
  /** Dropbox folders on this machine (personal, business, File Provider). */
  dropboxRoots: string[];
}

/** Where the pasted text could point, most likely first: the path as given
 *  (when it is a full path), then the same text under each Dropbox folder.
 *  Empty when the text can't be a path to a file the editor opens. */
export function pastedPathCandidates(text: string, env: PastedPathEnv): string[] {
  const s = unquotePastedPath(text);
  if (!OPENABLE_EXT.test(s) || !/[\\/]/u.test(s)) return [];
  const P = env.platform === 'win32' ? path.win32 : path.posix;
  const out: string[] = [];
  const add = (p: string): void => {
    const n = P.normalize(p);
    if (!out.includes(n)) out.push(n);
  };
  if (/^~[\\/]/u.test(s)) {
    add(P.join(env.home, s.slice(2)));
    return out;
  }
  const driveOrUnc = /^[A-Za-z]:[\\/]/u.test(s) || /^\\\\[^\\]/u.test(s);
  if (driveOrUnc) {
    // Only meaningful on Windows; elsewhere it names nothing.
    if (env.platform === 'win32') add(s);
    return out;
  }
  // Leading slash: a full POSIX path, or a Dropbox path. Try it as given
  // first (not on Windows, where "/Neg/1NC.docx" is only ever Dropbox's).
  if (/^[\\/]/u.test(s) && env.platform !== 'win32') add(s);
  const rel = s.replace(/^[\\/]+/u, '').split(/[\\/]+/u);
  for (const root of env.dropboxRoots) add(P.join(root, ...rel));
  return out;
}

export interface PastedPathDeps {
  env: PastedPathEnv;
  /** What the clipboard holds right now. */
  clipboardText: string;
  /** read-scope.ts: may main already serve this path? */
  isReadAllowed(p: string): Promise<boolean>;
  /** Whether `p` is an existing file (false when gone or unreadable). */
  isFile(p: string): Promise<boolean>;
  /** Grant `p` like a picked file. */
  grant(p: string): void;
}

/**
 * The file a pasted path names, or null. Read scope still holds: a path
 * already readable is served; any other one only when it is what the
 * clipboard holds right now, i.e. the user just pasted it, and then it is
 * granted like a picked file. Without that check a renderer could open any
 * file by name, quietly. A candidate that passes neither is never looked
 * at, so this can't be used to probe which files exist.
 */
export async function resolvePastedPath(text: string, deps: PastedPathDeps): Promise<string | null> {
  if (!text || text.length > 4096) return null;
  const fromClipboard = unquotePastedPath(deps.clipboardText) === unquotePastedPath(text);
  for (const candidate of pastedPathCandidates(text, deps.env)) {
    const allowed = await deps.isReadAllowed(candidate);
    if (!allowed && !fromClipboard) continue;
    if (!(await deps.isFile(candidate))) continue;
    if (!allowed) deps.grant(candidate);
    return candidate;
  }
  return null;
}
