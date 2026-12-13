/**
 * Flow presets and the "New flow" pop-up. A preset is a flow saved as a
 * starting point (its tabs, cells and arrows). The pop-up is built like the
 * "New document in…" one: the blank flow, then a Presets section with a
 * dashed button to make one and a row per preset, each with its key (1 blank,
 * 2–9 presets).
 */

import { isBackdropClick } from '../backdrop-click.js';
import { setIcon } from '../icons.js';
import { popOverlay, pushOverlay } from '../overlay-stack.js';
import { armDialogFocus, captureFocusForDialog, confirmDialog, installModalKeys } from '../text-prompt.js';
import { coerceFlowDoc, type FlowDoc } from './flow-model.js';

/** Keys 2–9 in the pop-up (1 is the blank flow). */
export const MAX_PRESETS = 8;
const PRESETS_KEY = 'pmd-flow-presets';

export interface FlowPreset {
  id: string;
  name: string;
  doc: FlowDoc;
}

/** The saved presets, oldest first (their numbers in the pop-up). */
export function loadPresets(): FlowPreset[] {
  try {
    const raw = JSON.parse(localStorage.getItem(PRESETS_KEY) || '[]') as unknown;
    if (!Array.isArray(raw)) return [];
    const out: FlowPreset[] = [];
    for (const p of raw as Partial<FlowPreset>[]) {
      const doc = p?.doc ? coerceFlowDoc(p.doc) : null;
      if (doc && typeof p.id === 'string' && typeof p.name === 'string') out.push({ id: p.id, name: p.name, doc });
    }
    return out.slice(0, MAX_PRESETS);
  } catch {
    return [];
  }
}

/** Add a preset, or replace the one with its id. False when there's no room
 *  or storage refused it. */
export function savePreset(preset: FlowPreset): boolean {
  const list = loadPresets();
  const at = list.findIndex((p) => p.id === preset.id);
  if (at >= 0) list[at] = preset;
  else if (list.length >= MAX_PRESETS) return false;
  else list.push(preset);
  return write(list);
}

export function deletePreset(id: string): void {
  write(loadPresets().filter((p) => p.id !== id));
}

function write(list: FlowPreset[]): boolean {
  try {
    localStorage.setItem(PRESETS_KEY, JSON.stringify(list));
    return true;
  } catch {
    return false;
  }
}

export interface PresetPickerActions {
  /** Start a blank flow. */
  blank(): void;
  /** Start a flow from a preset. */
  use(preset: FlowPreset): void;
  /** Make a new preset. */
  create(): void;
  edit(preset: FlowPreset): void;
  /** Join a flow someone shared. */
  join(): void;
}

let closeOpen: (() => void) | null = null;

export function openPresetPicker(actions: PresetPickerActions): void {
  closeOpen?.();
  const restoreFocus = captureFocusForDialog();
  const token = pushOverlay();
  const overlay = document.createElement('div');
  overlay.className = 'pmd-route-overlay pmd-flow-preset-overlay';
  const dialog = document.createElement('div');
  dialog.className = 'pmd-route-dialog pmd-slot-picker pmd-flow-preset-dialog';
  overlay.appendChild(dialog);

  let removeKeys: (() => void) | null = null;
  const close = (): void => {
    if (closeOpen !== close) return;
    closeOpen = null;
    removeKeys?.();
    popOverlay(token);
    overlay.remove();
    restoreFocus();
  };
  closeOpen = close;
  /** Close, then do it (so the flow can take the focus). */
  const pick = (run: () => void): void => {
    close();
    run();
  };
  overlay.addEventListener('click', (e) => {
    if (isBackdropClick(e, overlay)) close();
  });

  const button = (cls: string, label: string, run: () => void): HTMLButtonElement => {
    const b = document.createElement('button');
    b.type = 'button';
    b.className = cls;
    b.setAttribute('aria-label', label);
    b.addEventListener('click', run);
    return b;
  };
  /** A title with a muted line under it, as the picker's buttons have. */
  const label = (b: HTMLButtonElement, title: string, sub: string): void => {
    const strong = document.createElement('strong');
    strong.textContent = title;
    const span = document.createElement('span');
    span.textContent = sub;
    b.replaceChildren(strong, document.createElement('br'), span);
  };
  const tabNames = (doc: FlowDoc): string => doc.sheets.map((sh) => sh.name).join(' · ');

  const header = document.createElement('div');
  header.className = 'pmd-route-header';
  header.textContent = 'New flow…';
  dialog.appendChild(header);
  const x = button('pmd-route-x', 'Close', close);
  x.title = 'Close (Esc)';
  x.textContent = '×';
  dialog.appendChild(x);

  const blank = document.createElement('div');
  blank.className = 'pmd-flow-preset-list';
  dialog.appendChild(blank);
  const section = document.createElement('div');
  section.className = 'pmd-flow-preset-section';
  section.textContent = 'Presets';
  dialog.appendChild(section);

  const make = button('pmd-route-btn pmd-route-btn-new-window pmd-flow-preset-make', 'Make a preset', () =>
    pick(actions.create),
  );
  dialog.appendChild(make);

  const list = document.createElement('div');
  list.className = 'pmd-flow-preset-list';
  dialog.appendChild(list);

  const joinBtn = button('pmd-route-btn pmd-flow-preset-join', 'Join a shared flow', () => pick(actions.join));
  label(joinBtn, 'Join a shared flow', 'Paste the code someone sent you');
  dialog.appendChild(joinBtn);

  const cancel = button('pmd-route-cancel', 'Cancel', close);
  cancel.textContent = 'Cancel';
  dialog.appendChild(cancel);

  const row = (num: number, name: string, sub: string, run: () => void): HTMLButtonElement => {
    const b = button('pmd-route-btn pmd-flow-preset-pick', name, () => pick(run));
    label(b, name, sub);
    const kbd = document.createElement('kbd');
    kbd.className = 'pmd-route-kbd';
    kbd.textContent = String(num);
    b.appendChild(kbd);
    return b;
  };

  const render = (): void => {
    const presets = loadPresets();
    const full = presets.length >= MAX_PRESETS;
    make.disabled = full;
    label(make, 'Make a preset', full ? `${MAX_PRESETS} is the most; delete one first` : 'Set up tabs and cells to start flows from');
    blank.replaceChildren(row(1, 'Blank flow', 'An empty flow', actions.blank));
    list.replaceChildren();
    presets.forEach((p, i) => {
      const line = document.createElement('div');
      line.className = 'pmd-flow-preset-line';
      const editBtn = button('pmd-route-btn pmd-flow-preset-act', `Edit ${p.name}`, () => pick(() => actions.edit(p)));
      setIcon(editBtn, 'edit');
      editBtn.title = 'Edit preset';
      const delBtn = button('pmd-route-btn pmd-flow-preset-act is-delete', `Delete ${p.name}`, () => {
        void confirmDialog(`Delete the preset “${p.name}”? This can’t be undone.`, {
          title: 'Delete preset',
          okLabel: 'Delete',
          cancelLabel: 'Keep it',
        }).then((ok) => {
          if (!ok) return;
          deletePreset(p.id);
          render();
        });
      });
      setIcon(delBtn, 'trash');
      delBtn.title = 'Delete preset';
      line.append(row(i + 2, p.name, tabNames(p.doc), () => actions.use(p)), editBtn, delBtn);
      list.appendChild(line);
    });
  };
  render();

  document.body.appendChild(overlay);
  removeKeys = installModalKeys(dialog, token, (e) => {
    if (e.key === 'Escape') {
      close();
      return true;
    }
    if (e.metaKey || e.ctrlKey || e.altKey || !/^[1-9]$/.test(e.key)) return false;
    const n = Number(e.key);
    if (n === 1) pick(actions.blank);
    else {
      const p = loadPresets()[n - 2];
      if (p) pick(() => actions.use(p));
    }
    return true;
  });
  armDialogFocus(dialog, 'dialog', 'New flow');
}
