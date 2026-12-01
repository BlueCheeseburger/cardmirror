/**
 * "Already open" choice (fork, 2026-12-01).
 *
 * Opening a file that is already open used to jump straight to the open
 * copy (or refuse with a toast). Now the user picks: go to the open copy,
 * or open a second view of it (upstream's New Window: the same document
 * shown twice, not a second copy, so the two can never save over each
 * other).
 *
 * This module is only the question. The callers know where the open copy
 * is and what each answer means there:
 *   - three-pane, same window: focus that pane / the pane chooser for a view
 *   - single-pane, same window: stay / a linked window
 *   - another window: main brings it forward / that window opens the view
 */

import { promptForChoice } from './text-prompt.js';
import { getElectronHost } from './host/index.js';
import { webIsFileOpenElsewhere } from './window-coordination.js';
import { showToast } from './toast.js';

export type AlreadyOpenChoice = 'go' | 'second-view';

export interface AlreadyOpenPromptOptions {
  /** The file's name as shown to the user. */
  name: string;
  /** The open copy is in another window. */
  elsewhere?: boolean;
  /** Why a second view can't be opened here; the button is greyed out
   *  with this as its tooltip. Null / absent: it can. */
  secondViewUnavailable?: string | null;
}

/** The one line under the question: what a second view is. */
export const SECOND_VIEW_EXPLAINER =
  'A second view is the same document, not a copy: type in either and both change.';

/** Ask what to do about a file that is already open. Resolves 'go',
 *  'second-view', or null (Cancel / Esc). Enter picks 'go'. */
export function askAlreadyOpen(opts: AlreadyOpenPromptOptions): Promise<AlreadyOpenChoice | null> {
  return promptForChoice<AlreadyOpenChoice>({
    message: opts.elsewhere
      ? `"${opts.name}" is already open in another window.`
      : `"${opts.name}" is already open.`,
    detail: SECOND_VIEW_EXPLAINER,
    detailInline: true,
    choices: [
      { value: 'second-view', label: 'Open a second view', disabledReason: opts.secondViewUnavailable ?? null },
      { value: 'go', label: 'Go to it', primary: true },
    ],
  });
}

/** Tooltip for the greyed-out button on a document in a co-editing session. */
export const SECOND_VIEW_COLLAB_REASON =
  'A document in a co-editing session can’t have a second view yet.';

/**
 * The cross-window case, whole: if another window has `handle` open, ask
 * "Go to it / Open a second view" here, then have main act on that window
 * (bring it forward, or have it open the view: its pane chooser in
 * three-pane, a linked window in single-pane). The second view opens
 * where the document already lives, since a three-pane view can't reach
 * across windows.
 *
 * True when another window had the file (handled, whatever the answer);
 * false when none does and the caller should open it as usual. A window
 * that lets go of the file while the question is up reads as false too,
 * so the open goes ahead here rather than doing nothing.
 *
 * Web: browser tabs can't bring each other forward, so it keeps the old
 * toast and refuses.
 */
export async function resolveOpenElsewhere(handle: unknown, name: string): Promise<boolean> {
  if (handle == null) return false;
  const electron = getElectronHost();
  if (!electron) {
    if (!(await webIsFileOpenElsewhere(handle))) return false;
    showToast(`"${name}" is already open in another window.`);
    return true;
  }
  if (typeof handle !== 'string' || !handle) return false;
  const { takenByOther } = await electron.openPathCheck(handle, { focus: false });
  if (!takenByOther) return false;
  const choice = await askAlreadyOpen({ name, elsewhere: true });
  if (choice === null) return true;
  const { delivered } = await electron.actOnPathOwner(handle, choice === 'go' ? 'focus' : 'second-view');
  return delivered;
}
