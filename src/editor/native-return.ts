/**
 * Coming back from CardMirror Native: its note is merged into this app's
 * lists here. index.ts imports this first, because some of those lists (the
 * spelling dictionary) are read as their modules load. Only the first window
 * of a session is given the note.
 */

import { collectCarry, mergeCarry, storeCarry, type Carry, type CarryBase } from './native-carry.js';
import type { WorkspaceSnapshot } from './workspace-store.js';

interface ReturnNote {
  carry: Partial<Carry>;
  base: CarryBase;
  /** Left moments ago: the documents reopen. */
  fresh: boolean;
}
interface ReturnApi {
  nativeReturnNote?: () => ReturnNote | null;
  nativeReturnDone?: (base: CarryBase | null) => void;
}

let layout: WorkspaceSnapshot | null = null;
let clash: { kept: string | null } | null = null;

/** The windows Native had open, once: for this window to bring back. */
export function takeReturnedLayout(): WorkspaceSnapshot | null {
  const l = layout;
  layout = null;
  return l;
}

/** What to say about two unsaved flows, once. */
export function takeFlowClashMessage(): string | null {
  const c = clash;
  clash = null;
  if (!c) return null;
  return c.kept
    ? `You had unsaved flows in both apps. The one from Native is open; the one from here is under New flow as “${c.kept}”.`
    : 'You had unsaved flows in both apps. The one from here is open; the other is still in CardMirror Native.';
}

export function receiveFromNative(api: ReturnApi | undefined, newId: () => string): void {
  const note = api?.nativeReturnNote?.() ?? null;
  if (!note) return;
  let base: CarryBase | null = null;
  try {
    const { carry, flowClash } = mergeCarry(collectCarry(null), note.carry, note.base.electron ?? {}, note.base.native ?? {}, newId);
    storeCarry(carry);
    base = { electron: { ...carry, layout: null }, native: { ...note.carry, layout: null } };
    clash = flowClash;
    const windows = carry.layout as unknown as WorkspaceSnapshot | null;
    if (windows && Array.isArray(windows.windows) && Array.isArray(windows.docs)) {
      // This session follows Native's, so Native's windows are the last
      // workspace, not the ones this app had when it was left.
      for (const key of Object.keys(localStorage)) if (key.startsWith('pmd-live-')) localStorage.removeItem(key);
      localStorage.setItem('pmd-last-workspace', JSON.stringify(windows));
      if (note.fresh) layout = windows;
    }
  } catch (err) {
    console.warn('Could not take over from CardMirror Native:', err);
  } finally {
    api?.nativeReturnDone?.(base);
  }
}

if (typeof window !== 'undefined') {
  receiveFromNative((window as unknown as { electronAPI?: ReturnApi }).electronAPI, () => crypto.randomUUID());
}
