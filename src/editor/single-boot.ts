/**
 * Keep the app from starting twice in one window.
 *
 * index.ts is both the page's entry and a module others import (the
 * three-pane shell, loaded on demand). In a build those are one file. On the
 * dev server a module's address changes when its source does, so a change
 * landing between the page loading and the panes loading gave the window a
 * second copy of the whole app: two flow docks, each undoing the other's size
 * and covering its cells. This module imports nothing, so its own address
 * stays the same and it can tell.
 */

let started = false;

const RELOADED_KEY = 'pmd-second-boot-reload';
/** A second copy again this soon after a reload means reloading won't help. */
const RETRY_AFTER_MS = 10_000;

/** Called first thing by index.ts. A second copy stops here, and the window
 *  reloads to load the changed source cleanly. */
export function claimSingleBoot(reload: () => void = () => window.location.reload()): void {
  if (!started) {
    started = true;
    return;
  }
  const last = Number(sessionStorage.getItem(RELOADED_KEY) ?? 0);
  if (Date.now() - last > RETRY_AFTER_MS) {
    sessionStorage.setItem(RELOADED_KEY, String(Date.now()));
    reload();
  }
  throw new Error('CardMirror already started in this window: the source changed while it was loading. Reload to pick it up.');
}
