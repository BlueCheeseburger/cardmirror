/**
 * A file path pasted into Search Everything (fork, 2026-12-01): turn the
 * text into the file it names. Hidden feature: paste a path, press Enter,
 * the file opens.
 *
 * Accepted (see `pastedPathCandidates` for the loose forms):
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

/** Where the pasted (or typed) text could point, most likely first. Empty
 *  when the text can't be a path to a file the editor opens.
 *
 *  Besides full paths (as given) and Dropbox paths (under each Dropbox
 *  folder), the loose forms people write (fork, 2026-12-07):
 *   - backslashes on a Mac or Linux (`\Users\me\Downloads\1AC.docx`);
 *   - a full path without its leading slash (`Users/me/Downloads/1AC.docx`),
 *     or on Windows without its drive (`Users\me\…`, on the home drive);
 *   - a path from inside the home folder (`Downloads/1AC.docx`,
 *     `/Downloads/1AC.docx`), or starting at the home folder's own name
 *     (`me/Downloads/1AC.docx`);
 *   - a path starting at the Dropbox folder (`Dropbox/Neg/1NC.docx`,
 *     `Dropbox (Personal)/Neg/1NC.docx`). */
export function pastedPathCandidates(text: string, env: PastedPathEnv): string[] {
  let s = unquotePastedPath(text);
  if (!OPENABLE_EXT.test(s) || !/[\\/]/u.test(s)) return [];
  const win = env.platform === 'win32';
  const P = win ? path.win32 : path.posix;
  const out: string[] = [];
  const add = (p: string): void => {
    const n = P.normalize(p);
    if (!out.includes(n)) out.push(n);
  };
  const driveOrUnc = /^[A-Za-z]:[\\/]/u.test(s) || /^\\\\[^\\]/u.test(s);
  if (driveOrUnc) {
    // Only meaningful on Windows; elsewhere it names nothing.
    if (win) add(s);
    return out;
  }
  // On a Mac or Linux a backslash is never a folder separator people mean.
  if (!win) s = s.replace(/\\/gu, '/');
  if (/^~[\\/]/u.test(s)) {
    add(P.join(env.home, s.slice(2)));
    return out;
  }
  const leadingSlash = /^[\\/]/u.test(s);
  const rel = s.replace(/^[\\/]+/u, '').split(/[\\/]+/u).filter(Boolean);
  if (rel.length < 2) return out;
  const fold = (x: string): string => (win || env.platform === 'darwin' ? x.toLowerCase() : x);
  const root = win ? P.parse(env.home).root || 'C:\\' : '/';
  // As given: a full POSIX path (not on Windows, where "/Neg/1NC.docx" is
  // only ever Dropbox's), or the same without its leading slash / drive.
  if (leadingSlash && !win) add(s);
  const homeParts = env.home.split(/[\\/]+/u).filter(Boolean);
  const looksAbsolute = homeParts.length > 0 && fold(rel[0]!) === fold(win ? homeParts[1] ?? '' : homeParts[0]!);
  if (!leadingSlash && looksAbsolute) add(P.join(root, ...rel));
  if (win && looksAbsolute) add(P.join(root, ...rel));
  // Inside the home folder, or starting at its own name.
  const underHome = (): void => {
    const homeName = P.basename(env.home);
    if (fold(rel[0]!) === fold(homeName)) add(P.join(P.dirname(env.home), ...rel));
    else if (!looksAbsolute) add(P.join(env.home, ...rel));
  };
  const underDropbox = (): void => {
    // Starting at the Dropbox folder: drop that first part.
    if (/^dropbox\b/iu.test(rel[0]!)) {
      for (const r of env.dropboxRoots) add(P.join(r, ...rel.slice(1)));
    }
    // A Dropbox path, relative to the Dropbox folder.
    for (const r of env.dropboxRoots) add(P.join(r, ...rel));
  };
  // "/Neg/1NC.docx" is how Copy Dropbox file path writes it: Dropbox first.
  // "Downloads/1AC.docx" is more likely the home folder's.
  if (leadingSlash) {
    underDropbox();
    underHome();
  } else {
    underHome();
    underDropbox();
  }
  return out;
}

/** Whether `p` is inside `dir` (or is it). */
function isInside(p: string, dir: string, P: typeof path.posix): boolean {
  const r = P.relative(dir, p);
  return r === '' || (!r.startsWith('..') && !P.isAbsolute(r));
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
 * The file a pasted or typed path names, or null. Read scope still holds: a
 * path already readable is served; any other one when it is what the
 * clipboard holds right now (the user just pasted it), or when it is a
 * document inside the home folder or a Dropbox folder (typed by hand, like
 * `Downloads/1AC.docx`; fork, 2026-12-07), and it is then granted like a
 * picked file. Anywhere else (another disk, a system folder) it must be
 * pasted. A candidate that passes none of these is never looked at, so
 * this can't be used to probe which files exist there.
 */
export async function resolvePastedPath(text: string, deps: PastedPathDeps): Promise<string | null> {
  if (!text || text.length > 4096) return null;
  const fromClipboard = unquotePastedPath(deps.clipboardText) === unquotePastedPath(text);
  const P = deps.env.platform === 'win32' ? path.win32 : path.posix;
  const ownFolders = [deps.env.home, ...deps.env.dropboxRoots].filter(Boolean);
  for (const candidate of pastedPathCandidates(text, deps.env)) {
    const allowed = await deps.isReadAllowed(candidate);
    const own = OPENABLE_EXT.test(candidate) && ownFolders.some((d) => isInside(candidate, d, P));
    if (!allowed && !fromClipboard && !own) continue;
    if (!(await deps.isFile(candidate))) continue;
    if (!allowed) deps.grant(candidate);
    return candidate;
  }
  return null;
}
