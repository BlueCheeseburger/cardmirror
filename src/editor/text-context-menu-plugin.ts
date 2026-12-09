/**
 * Default right-click menu for editor text: Cut / Copy / Paste.
 *
 * Registered AFTER the image, link, and spellcheck context-menu
 * plugins, so it only sees right-clicks none of them claimed — it is
 * the editor's fallback menu, giving right-click a purpose everywhere
 * in the document. (Before this, a right-click on plain text did
 * nothing visible, which trained users to right-click repeatedly —
 * the exact posture behind the 2026-08-14 paintbrush incident.)
 *
 * Cut/Copy serialize through `view.serializeForClipboard`, so
 * transformCopied hooks and the schema's clipboard representation
 * apply exactly as a keyboard copy would, then write through the
 * shared clipboard-write ladder (main-process first; honest failure
 * toast — no silent failures). Cut only deletes AFTER the clipboard
 * write reports success, so a busy clipboard can never eat text.
 * Paste prefers the main-process html+text read on desktop (no
 * permission UI, rich flavor preserved); the web edition asks the
 * async clipboard API and, if the browser blocks it, tells the user
 * the keyboard shortcut instead of failing silently.
 *
 * Styling reuses `.pmd-nav-context-menu` to match the other context
 * menus; open/close is coordinated through the shared registry.
 */

import { Plugin } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import { showToast } from './toast.js';
import { writeClipboardHtml, CLIPBOARD_BUSY_MESSAGE } from './clipboard-write.js';
import { cutInPlaceApplies, markCutInPlace } from './cut-in-place.js';
import { getElectronHost } from './host/index.js';
import { registerOpenContextMenu, clearOpenContextMenu } from './context-menu-registry.js';
import { formatKeyForDisplay } from './ribbon-commands.js';
import { positionFloatingMenu } from './context-menu-position.js';
import { isRightClickContextMenu } from './context-menu-gate.js';
import { authorsFromCite } from './author-search.js';

/** Opens Search Everything with a query typed in (index.ts installs it;
 *  a module import would be circular). */
let openSearchWithQuery: ((query: string) => void) | null = null;
export function setTextMenuSearchOpener(fn: ((query: string) => void) | null): void {
  openSearchWithQuery = fn;
}

/** The cite-styled run of text at document position `pos` (the whole run,
 *  e.g. "Magness 25", however much of it the click was on), or null when
 *  the text there is not cite-styled. */
export function citeRunAt(view: EditorView, pos: number): string | null {
  const citeType = view.state.schema.marks['cite_mark'];
  if (!citeType) return null;
  const $pos = view.state.doc.resolve(pos);
  const block = $pos.parent;
  if (!block.isTextblock) return null;
  const offset = $pos.parentOffset;
  // The block's inline children as runs: where each starts, and whether
  // it is cite-styled.
  const runs: Array<{ from: number; to: number; text: string; cite: boolean }> = [];
  block.forEach((child, from) => {
    runs.push({
      from,
      to: from + child.nodeSize,
      text: child.isText ? child.text ?? '' : '',
      cite: child.isText && citeType.isInSet(child.marks) !== undefined,
    });
  });
  // The run under the click: the one containing `offset`, or the one
  // ending right there (a click on the last letter's right half).
  let at = runs.findIndex((r) => offset >= r.from && offset < r.to && r.cite);
  if (at < 0) at = runs.findIndex((r) => offset === r.to && r.cite);
  if (at < 0) return null;
  let first = at;
  let last = at;
  while (first > 0 && runs[first - 1]!.cite) first--;
  while (last < runs.length - 1 && runs[last + 1]!.cite) last++;
  const text = runs
    .slice(first, last + 1)
    .map((r) => r.text)
    .join('')
    .trim();
  return text || null;
}

/** "e a magness" for a cite reading "Magness 25": an author search for the
 *  cite's (first) author, the year left off. Null when no name is in it. */
export function authorSearchQueryForCite(cite: string): string | null {
  const author = citeAuthor(cite);
  return author ? `e a ${author}` : null;
}

/** The first author a cite names: one with a letter in it (a cite that
 *  is only a year names no one). */
function citeAuthor(cite: string): string | null {
  return authorsFromCite(cite).find((a) => /\p{L}/u.test(a)) ?? null;
}

export const textContextMenuPlugin: Plugin = new Plugin({
  props: {
    handleDOMEvents: {
      contextmenu(view, event) {
        // Image, link, and misspelling right-clicks were claimed by
        // their plugins (registered earlier); everything reaching
        // here gets the fallback menu — unless it is not a right-click
        // (Ctrl+click on macOS), which opens nothing and shows no
        // browser menu either.
        event.preventDefault();
        if (!isRightClickContextMenu(event)) return true;
        let cite: string | null = null;
        try {
          const at = view.posAtCoords({ left: event.clientX, top: event.clientY });
          cite = at ? citeRunAt(view, at.pos) : null;
        } catch {
          /* no layout to read the click from: the plain menu */
        }
        showTextContextMenu(event.clientX, event.clientY, view, cite);
        return true;
      },
    },
  },
});

interface MenuItem {
  label: string;
  /** Draw a divider above this item. */
  separatorBefore?: boolean;
  hint?: string;
  disabled?: boolean;
  action: () => void;
}

let openMenuEl: HTMLElement | null = null;

function showTextContextMenu(x: number, y: number, view: EditorView, cite: string | null = null): void {
  closeTextContextMenu();

  const sel = view.state.selection;
  const items: MenuItem[] = [
    {
      label: 'Cut',
      hint: formatKeyForDisplay('Mod-X'),
      disabled: sel.empty || !view.editable,
      action: () => void cutSelection(view),
    },
    {
      label: 'Copy',
      hint: formatKeyForDisplay('Mod-C'),
      disabled: sel.empty,
      action: () => void copySelection(view),
    },
    {
      label: 'Paste',
      hint: formatKeyForDisplay('Mod-V'),
      disabled: !view.editable,
      action: () => void pasteFromClipboard(view),
    },
  ];
  // Right-click on a cite (the author and year): find the author's cards.
  const query = cite ? authorSearchQueryForCite(cite) : null;
  if (query && openSearchWithQuery) {
    const open = openSearchWithQuery;
    const who = citeAuthor(cite!)!;
    items.push({
      label: `Search Cards by ${who.replace(/(^|[\s-])(\p{L})/gu, (_m, sep: string, c: string) => sep + c.toUpperCase())}`,
      separatorBefore: true,
      action: () => open(query),
    });
  }

  const menu = document.createElement('div');
  menu.className = 'pmd-nav-context-menu';
  for (const item of items) {
    if (item.separatorBefore) {
      const sep = document.createElement('div');
      sep.className = 'pmd-nav-context-separator';
      menu.appendChild(sep);
    }
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = 'pmd-nav-context-item';
    btn.textContent = item.label;
    if (item.hint) {
      const hint = document.createElement('span');
      hint.className = 'pmd-context-item-hint';
      hint.textContent = item.hint;
      btn.appendChild(hint);
    }
    if (item.disabled) {
      btn.disabled = true;
      btn.classList.add('pmd-nav-context-item-disabled');
    }
    // Keep focus (and the visible DOM selection Copy is about to
    // serialize) in the editor while the menu is clicked.
    btn.addEventListener('mousedown', (e) => e.preventDefault());
    btn.addEventListener('click', () => {
      if (item.disabled) return;
      closeTextContextMenu();
      item.action();
    });
    menu.appendChild(btn);
  }

  document.body.appendChild(menu);
  positionFloatingMenu(menu, x, y);

  openMenuEl = menu;
  registerOpenContextMenu(closeTextContextMenu);
  // Defer, so the contextmenu's own trailing events can't instantly
  // dismiss the menu (same reason the image menu defers).
  setTimeout(() => {
    window.addEventListener('mousedown', maybeCloseTextContextMenu, { capture: true });
    window.addEventListener('keydown', maybeCloseTextContextMenu, { capture: true });
  });
}

function closeTextContextMenu(): void {
  if (!openMenuEl) return;
  openMenuEl.remove();
  openMenuEl = null;
  clearOpenContextMenu(closeTextContextMenu);
  window.removeEventListener('mousedown', maybeCloseTextContextMenu, { capture: true });
  window.removeEventListener('keydown', maybeCloseTextContextMenu, { capture: true });
}

function maybeCloseTextContextMenu(e: MouseEvent | KeyboardEvent): void {
  if (e instanceof KeyboardEvent) {
    if (e.key === 'Escape') closeTextContextMenu();
    return;
  }
  if (!openMenuEl) return;
  if (!openMenuEl.contains(e.target as Node)) closeTextContextMenu();
}

/** Serialize the live selection exactly as a keyboard copy would and
 *  push it through the shared write ladder. Returns whether the
 *  clipboard actually took it (cut's delete is gated on this). */
async function copySelection(view: EditorView): Promise<boolean> {
  const sel = view.state.selection;
  if (sel.empty) return false;
  const { dom, text } = view.serializeForClipboard(sel.content());
  const ok = await writeClipboardHtml(dom.innerHTML, text);
  if (!ok) showToast(CLIPBOARD_BUSY_MESSAGE);
  view.focus();
  return ok;
}

async function cutSelection(view: EditorView): Promise<void> {
  // Whole units in a shared document are cut in place (cut-in-place.ts).
  const units = cutInPlaceApplies(view);
  if (units) {
    await markCutInPlace(view, units);
    view.focus();
    return;
  }
  if (!(await copySelection(view))) return; // failed copy must not delete
  if (view.state.selection.empty) return;
  view.dispatch(view.state.tr.deleteSelection().scrollIntoView());
  view.focus();
}

async function pasteFromClipboard(view: EditorView): Promise<void> {
  const deliver = (html: string, text: string): void => {
    view.focus();
    if (html) view.pasteHTML(html);
    else if (text) view.pasteText(text);
    // Both empty: clipboard has nothing pasteable — do nothing,
    // matching the keyboard shortcut's behavior.
  };

  const host = getElectronHost();
  if (host) {
    const rich = await host.clipboardReadHtml().catch(() => null);
    if (rich) {
      deliver(rich.html, rich.text);
      return;
    }
    // Older shell without the html read — text-only paste.
    const text = await host.clipboardReadText().catch(() => '');
    deliver('', text);
    return;
  }

  // Web edition: the async clipboard API, which the browser may gate
  // behind a permission prompt or refuse outright.
  try {
    if (navigator.clipboard?.read) {
      const clip = await navigator.clipboard.read();
      for (const item of clip) {
        if (item.types.includes('text/html')) {
          deliver(await (await item.getType('text/html')).text(), '');
          return;
        }
      }
      for (const item of clip) {
        if (item.types.includes('text/plain')) {
          deliver('', await (await item.getType('text/plain')).text());
          return;
        }
      }
      return; // nothing pasteable
    }
    if (navigator.clipboard?.readText) {
      deliver('', await navigator.clipboard.readText());
      return;
    }
    throw new Error('no async clipboard');
  } catch {
    showToast(
      `The browser blocked clipboard access — press ${formatKeyForDisplay('Mod-V')} to paste.`,
    );
  }
}
