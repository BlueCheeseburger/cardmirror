/**
 * Search Everything's hidden "paste a path, press Enter, it opens" (fork,
 * 2026-12-01). This half only decides whether the text in the bar is a file
 * path at all; main (apps/desktop/src/pasted-path.ts, which keeps its own
 * copy of `unquotePastedPath`) works out which file it names, Dropbox paths
 * included, and checks it may be read.
 */

const QUOTE_PAIRS: Array<[string, string]> = [
  ['"', '"'],
  ["'", "'"],
  ['“', '”'],
  ['‘', '’'],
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

/** Whether the bar holds a path to a file the editor opens: a folder
 *  separator and a .cmir / .docx / .cmir-journal ending, after any quotes.
 *  An ordinary search ("1NC.docx", "nuclear war") never matches. */
export function looksLikePastedPath(text: string): boolean {
  const s = unquotePastedPath(text);
  return /[\\/]/u.test(s) && /\.(cmir|docx|cmir-journal)$/iu.test(s) && !/[\r\n]/u.test(s);
}

/** The bar's text with a leading file-search prefix (`f `) dropped: a path
 *  pasted after `f ` opens too (fork, 2026-12-07). */
export function pastedPathText(barText: string): string {
  return barText.replace(/^\s*f\s+/iu, '');
}

/** The file name at the end of a path, either slash. */
export function pathFileName(p: string): string {
  return p.split(/[\\/]/u).pop() || p;
}
