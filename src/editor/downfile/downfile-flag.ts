/**
 * Whether this window is a Downfile window: a normal single-document
 * editor for the user's copy, with the canon file shown read-only
 * beside it (downfile-window.ts). The main process puts the flag on
 * the URL so it can be read before anything else boots; it never
 * changes for the life of the window.
 */

import { showToast } from '../toast.js';

export const IS_DOWNFILE_WINDOW: boolean =
  typeof location !== 'undefined' && location.hash.replace(/^#/, '') === 'downfile';

/** True when this Downfile window is Compare documents (fork, 2026-12-17):
 *  two files compared, merges made into an unsaved copy of the second. */
let compareMode = false;
export function setDownfileCompare(on: boolean): void {
  compareMode = on;
}
export function isDownfileCompare(): boolean {
  return compareMode;
}

/** Downfile's wording, reworded for Compare documents: the left file in
 *  place of "the canon", the merged copy in place of "your copy". */
export function dfText(s: string): string {
  if (!compareMode) return s;
  return s
    .replace(/\bthe canon's\b/g, "the left file's")
    .replace(/\bThe canon's\b/g, "The left file's")
    .replace(/\bthe canon\b/g, 'the left file')
    .replace(/\bThe canon\b/g, 'The left file')
    .replace(/\bcanon\b/g, 'left file')
    .replace(/\b(your|my) copy\b/g, 'the merged copy')
    .replace(/\bYour copy\b/g, 'The merged copy')
    .replace(/\byour version\b/g, 'the merged copy');
}

/** In a Downfile window, say why `what` is unavailable and return true. */
export function refuseInDownfile(what: string): boolean {
  if (!IS_DOWNFILE_WINDOW) return false;
  showToast(`${what} isn't available in a Downfile window. Use a regular CardMirror window.`);
  return true;
}
