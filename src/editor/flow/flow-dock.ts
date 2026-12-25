/**
 * The flow dock: a policy flow docked along the bottom of the window, under
 * the documents (one pane or three).
 *
 *  - A drag handle on its top edge resizes it. Its header has buttons to
 *    minimize it down to only the handle, or maximize it up to the ribbon.
 *  - While the flow has focus, the outline on the left becomes the flow's tab
 *    list, and the ribbon's formatting panel (Pocket, Hat, Block, Tag,
 *    Analytic, Undertag, Underline, Emphasis, Clear) styles flow cells.
 *    Click back into a document and both go back to normal.
 *  - The flow can be the speech doc: then ` (and Alt-`) from any document
 *    sends the card or section at the cursor into the flow, with no
 *    separate key.
 *  - It saves as .xlsx (flow-xlsx.ts). Until it has a file, the flow is kept
 *    in this window's storage so a reload doesn't lose it.
 *
 * DOM-only module: the data model and the pure edits are in flow-model.ts.
 */

import { createChipSpeechButton, type ChipSpeechButton } from '../chip-speech-button.js';
import { installInlineRename } from '../doc-rename.js';
import { getElectronHost, getHost } from '../host/index.js';
import { setIcon } from '../icons.js';
import { installNavResizeHandle } from '../nav-panel.js';
import type { ExtractError, ExtractResult, JumpResult } from '../plugin-api.js';
import { ribbonCommandForKey, ribbonKeyStringFor } from '../ribbon-commands.js';
import { settings } from '../settings.js';
import { confirmDialog, promptForText } from '../text-prompt.js';
import { showToast } from '../toast.js';
import {
  columnsForFormat,
  flowColumns,
  activeSheet,
  clearMarks,
  clearRange,
  cloneDoc,
  coerceFlowDoc,
  deleteCells,
  deleteRows,
  findFreeRun,
  getCell,
  getSheet,
  insertCells,
  insertRows,
  reindentUnderHat,
  underHat,
  isAffColumn,
  firstColumn,
  pfFirstSide,
  swapPfColumn,
  swapPfOrder,
  lastUsedRow,
  makeSheet,
  moveCells,
  newFlowDoc,
  newSheetId,
  nextSheetName,
  normRange,
  pasteTsv,
  rangeToTsv,
  setCell,
  setCellText,
  shiftIndent,
  toggleMark,
  uniqueSheetName,
  MAX_ROWS,
  type CellPos,
  type CellRange,
  type FlowArrow,
  type FlowCell,
  type FlowDoc,
  type FlowMark,
  type FlowSheet,
  type FlowSide,
} from './flow-model.js';
import { relayClient, ensureBakedRelay } from '../collab/collab-relay.js';
import { collabEnabled } from '../collab/collab-gate.js';
import { RoomsError } from '../collab/room-client.js';
import { closeFlowFind, openFlowFind, refreshFlowFind } from './flow-find.js';
import { flowLineColors } from './flow-lines.js';
import { FlowSession, decodeFlowCode, type FlowPeer, type FlowSessionStatus } from './flow-session.js';
import { revertChange } from './flow-sync-ops.js';
import { planFlowSend } from './flow-receive.js';
import { MAX_PRESETS, loadPresets, openPresetPicker, savePreset, type FlowPreset } from './flow-presets.js';
import { FlowXlsxError, flowToXlsx, isCardMirrorXlsx, xlsxToFlow } from './flow-xlsx.js';

export interface FlowDockDeps {
  /** Extract the card/section at the cursor of the focused document. */
  extract(): ExtractResult | ExtractError;
  /** Jump to the card a sent row came from. */
  jump(token: string): Promise<JumpResult>;
  /** The document marked as speech doc, if any. */
  getSpeechUid(): string | null;
  /** Unmark the speech document (the flow became the speech doc). */
  clearDocSpeech(): void;
  /** The app's "unsaved changes, save before closing?" pop-up. */
  confirmClose(name: string): Promise<'save' | 'saveAs' | 'discard' | 'cancel'>;
  /** The zoom the status bar shows may have changed (flow focus or zoom). */
  refreshZoom(): void;
  /** Fires when the speech-doc designation changes. */
  onSpeechChange(cb: () => void): void;
}

type DockMode = 'hidden' | 'min' | 'open' | 'max';

/** One flow at a time, shared by every window: localStorage holds it (a
 *  relaunch brings it back) and a BroadcastChannel carries each change to
 *  the other windows live. sessionStorage holds only what is this window's
 *  own: whether the dock is shown, its height, the tab it is on and whether
 *  it is this window's speech doc. */
const STATE_KEY = 'pmd-flow-state';
const SHARED_KEY = 'pmd-flow-shared';
const SYNC_CHANNEL = 'pmd-flow-sync';
/** Minimized: only the blue bar shows. */
const BAR_PX = 28;
const MIN_OPEN_PX = 120;
/** What a flow with no name yet is called. */
const UNNAMED = 'Untitled flow';
const DEFAULT_OPEN_PX = 300;
const UNDO_LIMIT = 200;

/** What every window shares. */
interface SharedState {
  doc: FlowDoc | null;
  fileName: string | null;
  handle: string | null;
  dirty: boolean;
  autosave: boolean;
  foreign: boolean;
  /** The window that last claimed the file (the one that saves in place
   *  without claiming it again). */
  claimer: string | null;
  /** The flow is shared over the relay (co-flowing). */
  coflow?: { code: string; host: boolean } | null;
}

/** How a change moves the undo history, so every window's stays the same. */
type StackOp = { op: 'push'; snap: string } | { op: 'undo' } | { op: 'redo' } | { op: 'reset' } | { op: 'none' };

interface SyncMessage {
  from: string;
  shared: SharedState;
  stack: StackOp;
}

/** This window's own part (sessionStorage). Older builds also kept the flow
 *  itself here; restore reads that once when there's no shared flow yet. */
interface PersistedState {
  doc: FlowDoc | null;
  fileName: string | null;
  /** Only path handles (desktop) survive a reload. */
  handle: string | null;
  dirty: boolean;
  mode: DockMode;
  height: number;
  isSpeech: boolean;
  /** This flow saves itself to its file after each change. */
  autosave: boolean;
  /** The outline becomes the flow's tabs while the flow has focus. */
  showTabs: boolean;
  zoom?: number;
  /** The file was made by another app: ask before saving over it. */
  foreign?: boolean;
}

// ── State ───────────────────────────────────────────────────────────────────

let deps: FlowDockDeps | null = null;
let doc: FlowDoc | null = null;
let fileName: string | null = null;
let fileHandle: unknown = null;
let dirty = false;
let mode: DockMode = 'hidden';
let openHeight = DEFAULT_OPEN_PX;
let isSpeech = false;
let focused = false;
let anchor: CellPos = { row: 0, col: 0 };
let head: CellPos = { row: 0, col: 0 };
/** One change, as the whole flow before and after it, so undo can take back
 *  just that change even when other people have edited since. */
interface UndoEntry {
  b: string;
  a: string;
}
const undoStack: UndoEntry[] = [];
const redoStack: UndoEntry[] = [];
let editing: { row: number; col: number; ta: HTMLTextAreaElement; typed: boolean; original: string; indent: number; hadIndent: number } | null = null;
let saveTimer: number | null = null;
let channel: BroadcastChannel | null = null;
/** The shared flow changed here and localStorage hasn't been written yet. */
let sharedPending = false;
/** Which window last claimed the file (SharedState.claimer). */
let claimer: string | null = null;
let autosaveTimer: number | null = null;
let autosaveOn = true;
/** The open file is a spreadsheet another app made (no CardMirror data):
 *  the first save over it asks, and autosave starts off. */
let foreignFile = false;
let showTabs = true;
/** This window's flow zoom (the status bar's − / + while the flow has focus). */
let zoom = 100;
/** Drawing an arrow (⌘L or the Arrow button): where it started, if the
 *  first click has landed. */
let drawMode = false;
let drawStart: { fx: number; fy: number } | null = null;
let drawCursor: { x: number; y: number } | null = null;
let hoveredArrow: string | null = null;
/** This window, among those sharing the flow. */
const WINDOW_TOKEN = newSheetId();
const RECENTS_KEY = 'pmd-flow-recents';

// ── DOM ─────────────────────────────────────────────────────────────────────

let dockEl!: HTMLElement;
let barEl!: HTMLElement;
let nameEl!: HTMLElement;
let tabNameEl!: HTMLElement;
let speechChip!: ChipSpeechButton;
let saveBtn!: HTMLButtonElement;
let autosaveBtn!: HTMLButtonElement;
let shareBtn!: HTMLButtonElement;
let expandBtn!: HTMLButtonElement;
let navBtn!: HTMLButtonElement;
let scrollEl!: HTMLElement;
let contentEl!: HTMLElement;
let gridEl!: HTMLElement;
let arrowsSvg!: SVGSVGElement;
let formatPanel: HTMLElement | null = null;
let orderBtn!: HTMLButtonElement;
let tabsEl!: HTMLElement;
let tabsListEl!: HTMLElement;

function el<K extends keyof HTMLElementTagNameMap>(tag: K, cls?: string, text?: string): HTMLElementTagNameMap[K] {
  const e = document.createElement(tag);
  if (cls) e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
}

/** A bar button, like the document bar's (doc-header.ts). Clicking one must
 *  not pull focus out of the grid (and so flip the outline back). */
function chipButton(cls: string, icon: Parameters<typeof setIcon>[1], title: string, onClick: () => void): HTMLButtonElement {
  const b = el('button', cls);
  b.type = 'button';
  b.title = title;
  b.setAttribute('aria-label', title);
  b.draggable = false;
  setIcon(b, icon);
  b.addEventListener('mousedown', (e) => e.preventDefault());
  b.addEventListener('click', (e) => {
    e.stopPropagation();
    onClick();
  });
  return b;
}

function buildDom(): void {
  dockEl = el('section', 'pmd-flow-dock');
  dockEl.id = 'pmd-flow-dock';
  dockEl.setAttribute('aria-label', 'Flow');

  // The bar: the same blue strip a document pane has, built from the pane
  // chip's own classes so it looks and behaves the same (focus blue, speech
  // amber, button states).
  // The whole bar is also the dock's resize handle (not its buttons or the
  // name, which has double-click to rename); the grip at its top says so.
  barEl = el('div', 'pmd-flow-bar');
  barEl.appendChild(el('span', 'pmd-flow-grip'));
  barEl.addEventListener('pointerdown', onBarDown);
  // Double-click anywhere on the bar renames, as on the name itself.
  barEl.addEventListener('dblclick', (e) => {
    if (!isBarControl(e.target)) nameEl.dispatchEvent(new MouseEvent('dblclick'));
  });
  const chip = el('div', 'pmd-pane-chip');
  speechChip = createChipSpeechButton(() => setSpeech(!isSpeech));
  chip.appendChild(speechChip.el);
  nameEl = el('span', 'pmd-pane-chip-name');
  chip.appendChild(nameEl);
  installInlineRename(nameEl, {
    currentName: () => (doc ? (fileName ? fileName.replace(/\.xlsx$/i, '') : UNNAMED) : null),
    commit: (typed) => void renameFlow(typed),
    restore: () => updateHeader(),
  });
  const tabNav = el('span', 'pmd-flow-tabnav');
  tabNav.appendChild(chipButton('pmd-flow-tabstep', 'chevron-left', 'Previous tab (⌘[)', () => stepSheet(-1)));
  tabNameEl = el('span', 'pmd-flow-tabname');
  tabNav.appendChild(tabNameEl);
  tabNav.appendChild(chipButton('pmd-flow-tabstep', 'chevron-right', 'Next tab (⌘])', () => stepSheet(1)));
  chip.appendChild(tabNav);
  // Public Forum only: who speaks first (updateHeader shows and labels it).
  orderBtn = el('button', 'pmd-flow-order');
  orderBtn.type = 'button';
  orderBtn.hidden = true;
  orderBtn.addEventListener('mousedown', (e) => e.preventDefault());
  orderBtn.addEventListener('click', (e) => {
    e.stopPropagation();
    switchPfOrder();
  });
  chip.appendChild(orderBtn);
  saveBtn = chipButton('pmd-pane-chip-save', 'save', 'Save the flow (⌘S)', () => void saveFlow(false));
  chip.appendChild(saveBtn);
  autosaveBtn = chipButton('pmd-pane-chip-autosave', 'autosave', 'Autosave', () => void toggleAutosave());
  chip.appendChild(autosaveBtn);
  // Shares the flow over the relay (co-flowing). Styled as the autosave
  // button is: lit while the flow is shared.
  shareBtn = chipButton('pmd-pane-chip-autosave pmd-pane-chip-share', 'link', 'Share this flow', onShareClick);
  chip.appendChild(shareBtn);
  expandBtn = chipButton('pmd-pane-chip-expand', 'expand', 'Expand the flow to the top. Hold Alt to minimize it to its handle instead.', () => {});
  expandBtn.addEventListener('click', (e) => {
    e.stopPropagation();
    if (e.altKey) setMode('min');
    else setMode(mode === 'max' ? 'open' : 'max');
  });
  chip.appendChild(expandBtn);
  navBtn = chipButton('pmd-pane-chip-nav', 'nav-toggle', 'Show the flow’s tabs in the outline', () => {
    showTabs = !showTabs;
    updateTabsVisibility();
    updateHeader();
    persistSoon();
  });
  chip.appendChild(navBtn);
  chip.appendChild(chipButton('pmd-pane-chip-close', 'close', 'Close', () => void closeFlow()));
  barEl.appendChild(chip);
  dockEl.appendChild(barEl);

  scrollEl = el('div', 'pmd-flow-scroll');
  gridEl = el('div', 'pmd-flow-grid');
  gridEl.tabIndex = 0;
  gridEl.setAttribute('role', 'grid');
  gridEl.addEventListener('keydown', onGridKey);
  gridEl.addEventListener('mousedown', onGridMouseDown);
  gridEl.addEventListener('dblclick', onGridDblClick);
  gridEl.addEventListener('contextmenu', onGridContextMenu);
  // The grid and the arrows over it share one positioned box, so an arrow's
  // fractions are of the same size the cells fill.
  contentEl = el('div', 'pmd-flow-content');
  contentEl.appendChild(gridEl);
  arrowsSvg = document.createElementNS('http://www.w3.org/2000/svg', 'svg');
  arrowsSvg.classList.add('pmd-flow-arrows');
  contentEl.appendChild(arrowsSvg);
  buildCellControls();
  scrollEl.appendChild(contentEl);
  scrollEl.appendChild(buildAddRows());
  dockEl.appendChild(scrollEl);
  new ResizeObserver(() => drawArrows()).observe(contentEl);

  // The tab list, laid over the outline while the flow has focus.
  tabsEl = el('aside', 'pmd-flow-tabs');
  tabsEl.id = 'pmd-flow-tabs';
  tabsEl.setAttribute('aria-label', 'Flow tabs');
  const th = el('div', 'pmd-flow-tabs-head');
  th.appendChild(el('span', 'pmd-flow-tabs-title', 'Flow tabs'));
  tabsEl.appendChild(th);
  tabsListEl = el('div', 'pmd-flow-tabs-list');
  tabsListEl.setAttribute('role', 'listbox');
  tabsEl.appendChild(tabsListEl);
  const add = el('div', 'pmd-flow-tabs-add');
  const addAff = el('button', 'pmd-flow-tabs-addbtn pmd-flow-aff', '+ Aff tab');
  const addNeg = el('button', 'pmd-flow-tabs-addbtn pmd-flow-neg', '+ Neg tab');
  for (const [b, side] of [[addAff, 'aff'], [addNeg, 'neg']] as const) {
    b.type = 'button';
    b.addEventListener('mousedown', (e) => e.preventDefault());
    b.addEventListener('click', () => addSheet(side));
    add.appendChild(b);
  }
  tabsEl.appendChild(add);
  // The outline's own resize handle, so its width can be dragged while it
  // shows the flow's tabs too (same width, same setting).
  installNavResizeHandle(tabsEl);
  document.body.appendChild(tabsEl);
}

// ── Mode / layout ───────────────────────────────────────────────────────────

function maxOpenPx(): number {
  // `||`: with the home screen up the ribbon and status bar measure 0.
  const ribbon = document.getElementById('ribbon')?.getBoundingClientRect().height || 64;
  const status = document.getElementById('status-bar')?.getBoundingClientRect().height || 28;
  return Math.max(MIN_OPEN_PX, window.innerHeight - ribbon - status);
}

function applyLayout(): void {
  const root = document.documentElement;
  const body = document.body;
  body.classList.toggle('pmd-flow-open', mode !== 'hidden');
  body.classList.toggle('pmd-flow-min', mode === 'min');
  body.classList.toggle('pmd-flow-max', mode === 'max');
  // Not in the page until it is first shown: its bar reuses the document
  // pane bar's classes, which shouldn't turn up when there's no flow.
  if (mode !== 'hidden' && !dockEl.isConnected) body.appendChild(dockEl);
  dockEl.dataset['mode'] = mode;
  let h = 0;
  if (mode === 'min') h = BAR_PX;
  else if (mode === 'open') h = Math.min(Math.max(openHeight, MIN_OPEN_PX), maxOpenPx() - 40);
  else if (mode === 'max') h = maxOpenPx();
  root.style.setProperty('--pmd-flow-dock-h', `${Math.round(h)}px`);
  expandBtn.setAttribute('aria-pressed', mode === 'max' ? 'true' : 'false');
  expandBtn.title = mode === 'max'
    ? 'Restore the flow to its size. Hold Alt to minimize it to its handle instead.'
    : 'Expand the flow to the top. Hold Alt to minimize it to its handle instead.';
  if (mode === 'hidden' || mode === 'min') setFocused(false);
  updateTabsVisibility();
  // Panes size from #app's height; let anything listening for a resize
  // (pane layout, comments column) re-measure.
  window.dispatchEvent(new Event('resize'));
}

function setMode(next: DockMode): void {
  if (next !== 'hidden' && !doc) {
    void newFlow();
    return;
  }
  if (next !== 'hidden' && mode === 'hidden') render();
  mode = next;
  applyLayout();
  persistSoon();
  if (next === 'open' || next === 'max') gridEl.focus({ preventScroll: true });
}

/** A part of the bar that does its own thing rather than resizing. */
function isBarControl(target: EventTarget | null): boolean {
  return target instanceof Element && !!target.closest('button, input, .pmd-pane-chip-name');
}

function onBarDown(e: PointerEvent): void {
  if (e.button !== 0 || isBarControl(e.target)) return;
  e.preventDefault();
  const handle = e.currentTarget as HTMLElement;
  handle.setPointerCapture(e.pointerId);
  const startY = e.clientY;
  const startH = mode === 'open' ? openHeight : mode === 'max' ? maxOpenPx() : BAR_PX;
  let moved = false;
  const move = (ev: PointerEvent): void => {
    const dy = startY - ev.clientY;
    if (!moved && Math.abs(dy) < 3) return;
    moved = true;
    const h = startH + dy;
    if (h < MIN_OPEN_PX / 2) {
      mode = 'min';
    } else if (h > maxOpenPx() - 20) {
      mode = 'max';
    } else {
      mode = 'open';
      openHeight = Math.max(MIN_OPEN_PX, h);
    }
    applyLayout();
  };
  const up = (): void => {
    handle.removeEventListener('pointermove', move);
    handle.removeEventListener('pointerup', up);
    handle.removeEventListener('pointercancel', up);
    persistSoon();
  };
  handle.addEventListener('pointermove', move);
  handle.addEventListener('pointerup', up);
  handle.addEventListener('pointercancel', up);
}

// ── Focus: outline ↔ tabs, ribbon styles ────────────────────────────────────

function setFocused(on: boolean): void {
  if (focused === on) return;
  focused = on;
  if (!on) closeFlowFind(false);
  document.body.classList.toggle('pmd-flow-focused', on);
  // Blue like a focused pane's bar while the flow has focus.
  barEl.classList.toggle('pmd-pane-focused', on);
  updateTabsVisibility();
  deps?.refreshZoom();
}

// ── Zoom ────────────────────────────────────────────────────────────────────

function clampFlowZoom(pct: number): number {
  return Math.max(50, Math.min(200, Math.round(pct / 10) * 10));
}

function setZoomPct(pct: number): void {
  zoom = clampFlowZoom(pct);
  applyAppearance();
  drawArrows();
  hideCellControls();
  deps?.refreshZoom();
  persistSoon();
}

/** The flow's zoom while it has focus, else null (a document's shows). */
export function flowZoomPct(): number | null {
  return focused ? zoom : null;
}

/** Zoom in or out. False = the flow doesn't have focus; zoom the document. */
export function flowZoomBy(deltaPct: number): boolean {
  if (!focused) return false;
  setZoomPct(zoom + deltaPct);
  return true;
}

export function flowZoomReset(): boolean {
  if (!focused) return false;
  setZoomPct(100);
  return true;
}

function updateTabsVisibility(): void {
  const show = showTabs && focused && (mode === 'open' || mode === 'max');
  tabsEl.hidden = !show;
  if (show) renderTabs();
}

function onDocFocusIn(e: FocusEvent): void {
  const t = e.target as Element | null;
  if (!t || !(t instanceof Element)) return;
  if (dockEl.contains(t) || tabsEl.contains(t) || formatPanel?.contains(t)) {
    setFocused(true);
    return;
  }
  // Any document editor (or its pane) takes the outline back. Ribbon
  // buttons, dialogs and menus leave the flow focused.
  if (t.closest('.ProseMirror, #app, .pmd-nav-panel, .pmd-multi-nav')) setFocused(false);
}

function onDocMouseDown(e: MouseEvent): void {
  const t = e.target as Element | null;
  if (!t || !(t instanceof Element)) return;
  if (focused && t.closest('#app')) setFocused(false);
}

/** The ribbon's own inline-mark buttons, which keep working on the flow. */
const RIBBON_MARK_BUTTONS: Record<string, FlowMark> = {
  'bold-btn': 'bold',
  'italic-btn': 'italic',
  'plain-underline-btn': 'underline',
  'strikethrough-btn': 'strike',
};

/** Capture-phase: while the flow has focus, the ribbon's bold, italic,
 *  underline and strikethrough buttons style the flow's cells instead of the
 *  document behind it. (The Verbatim styles panel is swapped for the flow's
 *  own while the flow has focus; see buildFormatPanel.) */
function onRibbonClick(e: MouseEvent): void {
  if (!focused || !doc) return;
  const btn = (e.target as Element | null)?.closest?.('button');
  if (!btn || !btn.id) return;
  const mark = RIBBON_MARK_BUTTONS[btn.id];
  if (!mark) return;
  e.preventDefault();
  e.stopImmediatePropagation();
  runMark(mark);
  gridEl.focus({ preventScroll: true });
}

/** The flow's styles panel: Policy Flow's five styles and its cell tools.
 *  It sits where the Verbatim styles panel is and replaces it (CSS) while
 *  the flow has focus. */
function buildFormatPanel(): void {
  const host = document.getElementById('formatting-panel');
  if (!host?.parentElement) return;
  const panel = el('div', 'ribbon-formatting-panel pmd-flow-format-panel');
  panel.id = 'flow-format-panel';
  panel.setAttribute('role', 'group');
  panel.setAttribute('aria-label', 'Flow styles');
  const mod = /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl+';
  const shift = mod === '⌘' ? '⇧' : 'Shift+';
  const items: { label: string; cls: string; title: string; run: () => void }[] = [
    { label: 'B', cls: 'is-bold', title: `Bold (${mod}B)`, run: () => runMark('bold') },
    { label: 'I', cls: 'is-italic', title: `Italic (${mod}I)`, run: () => runMark('italic') },
    { label: 'U', cls: 'is-underline', title: `Underline (${mod}U)`, run: () => runMark('underline') },
    { label: 'U', cls: 'is-dunder', title: `Double underline (${mod}${shift}U)`, run: () => runMark('dunder') },
    { label: 'S', cls: 'is-strike', title: `Strikethrough (${mod}${shift}X)`, run: () => runMark('strike') },
    { label: '→ Arrow', cls: 'pmd-flow-arrow-btn', title: `Draw an arrow: click where it starts, then where it ends (${mod}L)`, run: () => toggleDrawMode() },
    { label: 'Clear', cls: '', title: 'Clear the styles', run: () => runMark(null) },
  ];
  for (const it of items) {
    const b = el('button', `formatting-panel-btn pmd-flow-format-btn ${it.cls}`.trim(), it.label);
    b.type = 'button';
    b.title = it.title;
    b.addEventListener('mousedown', (e) => e.preventDefault());
    b.addEventListener('click', () => {
      it.run();
      if (!drawMode) gridEl.focus({ preventScroll: true });
    });
    panel.appendChild(b);
  }
  host.parentElement.insertBefore(panel, host.nextSibling);
  formatPanel = panel;
}

/** Apply a style to the selection (null = Clear). */
function runMark(mark: FlowMark | null): void {
  if (!doc) return;
  if (editing) commitEdit();
  const sheet = activeSheet(doc);
  const range = selRange();
  change(() => {
    withHats(sheet, range, () => {
      if (mark) toggleMark(sheet, range, mark);
      else clearMarks(sheet, range);
    });
  });
}

/** Hat (F5) is bold and double underlined, block (F6) bold and underlined:
 *  both on, or both off when every cell already has them. */
function runHeading(line: 'dunder' | 'underline'): void {
  if (!doc) return;
  if (editing) commitEdit();
  const sheet = activeSheet(doc);
  const range = selRange();
  const cells = (): FlowCell[] => {
    const out: FlowCell[] = [];
    for (let r = range.r1; r <= range.r2; r++)
      for (let c = range.c1; c <= range.c2; c++) {
        const cell = getCell(sheet, r, c);
        if (cell?.text) out.push(cell);
      }
    return out;
  };
  const on = !cells().every((c) => c.bold && c[line]);
  change(() => {
    withHats(sheet, range, () => {
      for (const c of cells()) {
        delete c.underline;
        delete c.dunder;
        if (on) c.bold = c[line] = true;
        else delete c.bold;
      }
    });
  });
}

/** Run a style change, then move what's under any cell that became a hat or
 *  stopped being one. */
function withHats(sheet: FlowSheet, range: CellRange, fn: () => void): void {
  const was: [number, number, boolean][] = [];
  for (let r = range.r1; r <= range.r2; r++)
    for (let c = range.c1; c <= range.c2; c++) was.push([r, c, !!getCell(sheet, r, c)?.dunder]);
  fn();
  for (const [r, c, hat] of was) if (!!getCell(sheet, r, c)?.dunder !== hat) reindentUnderHat(sheet, r, c);
}

function insertCellAtSelection(): void {
  if (!doc) return;
  if (editing) commitEdit();
  const sheet = activeSheet(doc);
  const r = selRange();
  change(() => insertCells(sheet, r.r1, r.c1, r.c2));
  anchor = { row: r.r1, col: r.c1 };
  head = { row: r.r1, col: r.c2 };
  paintSelection();
}

function moveSelection(dir: -1 | 1): void {
  if (!doc) return;
  if (editing) commitEdit();
  const sheet = activeSheet(doc);
  const r = selRange();
  let moved = false;
  change(() => {
    moved = moveCells(sheet, r, dir);
  });
  if (!moved) return;
  anchor = { row: anchor.row + dir, col: anchor.col };
  head = { row: head.row + dir, col: head.col };
  paintSelection();
  scrollCellIntoView(head);
}

// ── Adding rows ─────────────────────────────────────────────────────────────

let addRowsInput!: HTMLInputElement;
let addRowsBtn!: HTMLButtonElement;
let addRowsText!: HTMLElement;

/** "Add [100] more rows at the bottom", under the last row, as Policy Flow
 *  and spreadsheets have it. */
function buildAddRows(): HTMLElement {
  const bar = el('div', 'pmd-flow-addrows');
  addRowsBtn = el('button', 'pmd-flow-addrows-btn', 'Add');
  addRowsBtn.type = 'button';
  addRowsInput = el('input', 'pmd-flow-addrows-count');
  addRowsInput.value = '100';
  addRowsInput.inputMode = 'numeric';
  addRowsInput.setAttribute('aria-label', 'How many rows to add');
  addRowsText = el('span');
  const add = (): void => {
    if (!doc) return;
    const sheet = activeSheet(doc);
    const n = Math.min(parseInt(addRowsInput.value, 10) || 0, MAX_ROWS - sheet.rows);
    if (n > 0) change(() => { sheet.rows += n; });
  };
  addRowsBtn.addEventListener('mousedown', (e) => e.preventDefault());
  addRowsBtn.addEventListener('click', add);
  addRowsInput.addEventListener('input', () => {
    addRowsInput.value = addRowsInput.value.replace(/\D/g, '').slice(0, 3);
  });
  addRowsInput.addEventListener('keydown', (e) => {
    e.stopPropagation();
    if (e.key !== 'Enter') return;
    e.preventDefault();
    add();
  });
  bar.append(addRowsBtn, addRowsInput, addRowsText);
  return bar;
}

function updateAddRows(sheet: FlowSheet): void {
  const full = sheet.rows >= MAX_ROWS;
  addRowsBtn.disabled = full;
  addRowsInput.disabled = full;
  addRowsText.textContent = full ? `more rows at the bottom: ${MAX_ROWS} is the limit` : 'more rows at the bottom';
}

// ── Cell hover buttons (Policy Flow's) ──────────────────────────────────────
// ▲ ▼ at the top right of the cell under the pointer move it; a round +
// on a cell's bottom border inserts a cell below it in that column. One set
// of buttons, moved to wherever the pointer is.

let upBtn!: HTMLButtonElement;
let downBtn!: HTMLButtonElement;
let insertBtn!: HTMLButtonElement;
let moveBox!: HTMLElement;
let moveAt: CellPos | null = null;
let insertAfter: CellPos | null = null;
/** How close to a border (px) the + shows. */
const GAP_PX = 6;

function buildCellControls(): void {
  const button = (cls: string, text: string, label: string, run: () => void): HTMLButtonElement => {
    const b = el('button', cls, text);
    b.type = 'button';
    b.title = label;
    b.setAttribute('aria-label', label);
    b.addEventListener('mousedown', (e) => {
      e.preventDefault();
      e.stopPropagation();
    });
    b.addEventListener('click', (e) => {
      e.stopPropagation();
      run();
      gridEl.focus({ preventScroll: true });
    });
    return b;
  };
  const mod = /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl+';
  moveBox = el('div', 'pmd-flow-movebtns');
  upBtn = button('pmd-flow-movebtn', '▲', `Move up (${mod}↑)`, () => hoverMove(-1));
  downBtn = button('pmd-flow-movebtn', '▼', `Move down (${mod}↓)`, () => hoverMove(1));
  moveBox.append(upBtn, downBtn);
  insertBtn = button('pmd-flow-insertbtn', '+', 'Insert cell below', hoverInsert);
  contentEl.append(moveBox, insertBtn);
  hideCellControls();
  contentEl.addEventListener('mousemove', onCellHover);
  contentEl.addEventListener('mouseleave', hideCellControls);
}

function hideCellControls(): void {
  moveBox.hidden = true;
  insertBtn.hidden = true;
  moveAt = insertAfter = null;
}

function onCellHover(e: MouseEvent): void {
  const target = e.target as Element;
  // On the buttons themselves: leave them where they are.
  if (target.closest('.pmd-flow-movebtns, .pmd-flow-insertbtn')) return;
  const p = drawMode || !doc ? null : cellFromEvent(e);
  const cell = p ? cellEl(p.row, p.col) : null;
  if (!p || !cell || cell.classList.contains('is-unused')) {
    hideCellControls();
    return;
  }
  const rows = activeSheet(doc!).rows;
  moveAt = p;
  moveBox.hidden = false;
  moveBox.style.left = `${cell.offsetLeft + cell.offsetWidth - 17}px`;
  moveBox.style.top = `${cell.offsetTop + 2}px`;
  upBtn.hidden = p.row === 0;
  downBtn.hidden = p.row >= rows - 1;

  const box = cell.getBoundingClientRect();
  const below = box.bottom - e.clientY <= GAP_PX && p.row < rows - 1;
  const above = e.clientY - box.top <= GAP_PX && p.row > 0;
  const gapCell = below ? cell : above ? cellEl(p.row - 1, p.col) : null;
  insertBtn.hidden = !gapCell;
  insertAfter = gapCell ? { row: below ? p.row : p.row - 1, col: p.col } : null;
  if (gapCell) {
    insertBtn.style.left = `${gapCell.offsetLeft + gapCell.offsetWidth / 2}px`;
    insertBtn.style.top = `${gapCell.offsetTop + gapCell.offsetHeight}px`;
  }
}

function hoverMove(dir: -1 | 1): void {
  const p = moveAt;
  if (!p || !doc) return;
  if (editing) commitEdit();
  anchor = head = p;
  moveSelection(dir);
  hideCellControls();
}

function hoverInsert(): void {
  const p = insertAfter;
  if (!p || !doc) return;
  if (editing) commitEdit();
  anchor = head = { row: p.row + 1, col: p.col };
  insertCellAtSelection();
  hideCellControls();
}

// ── Undo / change tracking / persistence ────────────────────────────────────

function change(fn: () => void): void {
  if (!doc) return;
  const b = JSON.stringify(doc);
  fn();
  const entry: UndoEntry = { b, a: JSON.stringify(doc) };
  undoStack.push(entry);
  if (undoStack.length > UNDO_LIMIT) undoStack.shift();
  redoStack.length = 0;
  markDirty({ op: 'push', snap: JSON.stringify(entry) });
  render();
}

function markDirty(stack: StackOp): void {
  dirty = true;
  updateHeader();
  share(stack);
  scheduleAutosave();
  if (!preset) session?.localChanged();
}

/** Take back or redo one change on the flow as it is now. */
function replay(from: string, to: string): void {
  if (!doc) return;
  const was = doc.columns;
  doc = revertChange(doc, JSON.parse(from) as FlowDoc, JSON.parse(to) as FlowDoc, gutterShare());
  followPfOrder(was);
}

/** The share of the grid's width the row numbers take. */
function gutterShare(): number {
  const corner = gridEl.querySelector<HTMLElement>('.pmd-flow-corner');
  return corner && gridEl.offsetWidth ? corner.offsetWidth / gridEl.offsetWidth : 0;
}

/** The PF bar button: switch who speaks first. */
function switchPfOrder(): void {
  if (!doc) return;
  if (editing) commitEdit();
  const was = doc.columns;
  change(() => {
    swapPfOrder(doc!, gutterShare());
    followPfOrder(was);
  });
}

/** The speaking order may have been switched (here, by undo, in another
 *  window or by someone else): keep the selection and the cell being typed in
 *  on the speech they were on. `was`: the columns before. */
function followPfOrder(was: readonly string[] | undefined): void {
  const before = pfFirstSide(was);
  const now = pfFirstSide(doc?.columns);
  if (!before || !now || before === now) return;
  anchor = { ...anchor, col: swapPfColumn(anchor.col) };
  head = { ...head, col: swapPfColumn(head.col) };
  if (editing) editing.col = swapPfColumn(editing.col);
}

function undo(): void {
  const entry = undoStack.pop();
  if (!doc || !entry) return;
  redoStack.push(entry);
  replay(entry.b, entry.a);
  markDirty({ op: 'undo' });
  clampSelection();
  render();
}

function redo(): void {
  const entry = redoStack.pop();
  if (!doc || !entry) return;
  undoStack.push(entry);
  replay(entry.a, entry.b);
  markDirty({ op: 'redo' });
  clampSelection();
  render();
}

function persistSoon(): void {
  if (saveTimer !== null) window.clearTimeout(saveTimer);
  saveTimer = window.setTimeout(persistNow, 300);
}

function persistNow(): void {
  saveTimer = null;
  // A preset being made is this window's own draft: nothing of it is stored.
  if (preset) return;
  const local: Partial<PersistedState> & { activeSheet?: string } = {
    mode,
    height: openHeight,
    isSpeech,
    showTabs,
    zoom,
    activeSheet: doc?.activeSheet,
  };
  try {
    sessionStorage.setItem(STATE_KEY, JSON.stringify(local));
    if (sharedPending) {
      sharedPending = false;
      localStorage.setItem(SHARED_KEY, JSON.stringify(sharedState()));
    }
  } catch {
    /* quota: the file is the real copy */
  }
}

function sharedState(): SharedState {
  return {
    doc,
    fileName,
    handle: typeof fileHandle === 'string' ? fileHandle : null,
    dirty,
    autosave: autosaveOn,
    foreign: foreignFile,
    claimer,
    coflow,
  };
}

/** The shared flow changed in this window: tell the others now, and write
 *  it for a relaunch shortly. */
function share(stack: StackOp): void {
  if (preset) return;
  sharedPending = true;
  persistSoon();
  if (!channel) return;
  try {
    channel.postMessage({ from: WINDOW_TOKEN, shared: sharedState(), stack } satisfies SyncMessage);
  } catch {
    /* a closed channel: the other windows read localStorage on their next load */
  }
}

/** A flow from elsewhere (another window, undo) keeps the tab this window is
 *  on, when that tab still exists. */
function keepLocalSheet(next: FlowDoc): FlowDoc {
  const mine = doc?.activeSheet;
  if (mine && mine !== next.activeSheet && next.sheets.some((s) => s.id === mine)) next.activeSheet = mine;
  return next;
}

function applyShared(s: Partial<SharedState>): void {
  const next = s.doc ? coerceFlowDoc(s.doc) : null;
  doc = next ? keepLocalSheet(next) : null;
  fileName = typeof s.fileName === 'string' ? s.fileName : null;
  fileHandle = typeof s.handle === 'string' ? s.handle : null;
  dirty = s.dirty === true;
  autosaveOn = typeof s.autosave === 'boolean' ? s.autosave : settings.get('flowAutosave');
  foreignFile = s.foreign === true;
  claimer = typeof s.claimer === 'string' ? s.claimer : null;
  coflow = s.coflow && typeof s.coflow.code === 'string' ? { code: s.coflow.code, host: s.coflow.host === true } : null;
}

/** Another window changed the flow: show its version here. */
function onSyncMessage(e: MessageEvent): void {
  const msg = e.data as SyncMessage | null;
  if (!msg || msg.from === WINDOW_TOKEN || !msg.shared) return;
  // Making a preset: the shared flow is read again when it's done.
  if (preset) return;
  const prevHandle = fileHandle;
  const heldHere = claimer === WINDOW_TOKEN;
  // A save there may have left a save timer here with nothing to do.
  if (autosaveTimer !== null && msg.shared.dirty === false) {
    window.clearTimeout(autosaveTimer);
    autosaveTimer = null;
  }
  const wasColumns = doc?.columns;
  applyShared(msg.shared);
  // A different flow ('reset') starts its own selection.
  if (msg.stack.op !== 'reset') followPfOrder(wasColumns);
  // This window held a file the flow no longer uses (another flow opened,
  // or it was renamed or saved elsewhere there): let it go.
  if (heldHere && prevHandle && prevHandle !== fileHandle) releasePath(prevHandle);
  switch (msg.stack.op) {
    case 'push':
      undoStack.push(JSON.parse(msg.stack.snap) as UndoEntry);
      if (undoStack.length > UNDO_LIMIT) undoStack.shift();
      redoStack.length = 0;
      break;
    case 'undo': {
      const entry = undoStack.pop();
      if (entry) redoStack.push(entry);
      break;
    }
    case 'redo': {
      const entry = redoStack.pop();
      if (entry) undoStack.push(entry);
      break;
    }
    case 'reset':
      undoStack.length = 0;
      redoStack.length = 0;
      if (editing) {
        editing = null; // a different flow: the edit in progress has no cell
      }
      if (doc) anchor = head = { row: 0, col: firstColumn(doc, activeSheet(doc).side) };
      break;
    case 'none':
      break;
  }
  if (!doc) {
    if (mode !== 'hidden') {
      mode = 'hidden';
      applyLayout();
    }
    updateHeader();
    persistSoon();
    return;
  }
  syncCoflow();
  session?.localChanged();
  clampSelection();
  // A flow made or opened in another window shows here shrunk to its bar; a
  // window that has it open stays as it is.
  if (mode === 'hidden') {
    mode = 'min';
    applyLayout();
  }
  render();
  persistSoon();
}

/** Load a persisted state. False when there was nothing readable. */
function restoreLocal(raw: string | null): Partial<PersistedState> & { activeSheet?: string } {
  if (!raw) return {};
  try {
    return JSON.parse(raw) as Partial<PersistedState> & { activeSheet?: string };
  } catch {
    return {}; // unreadable: start fresh
  }
}

/** The shared flow from localStorage, then this window's own view of it
 *  (a reload keeps the dock as it was; a new window shows the flow as its
 *  handle). */
function restoreState(): void {
  let local: Partial<PersistedState> & { activeSheet?: string } = {};
  let shared: Partial<SharedState> | null = null;
  try {
    local = restoreLocal(sessionStorage.getItem(STATE_KEY));
    const raw = localStorage.getItem(SHARED_KEY);
    if (raw) shared = JSON.parse(raw) as Partial<SharedState>;
    else {
      // Older builds: each window had its own flow, the last one closed in
      // localStorage under the window key.
      const old = (local.doc ? local : restoreLocal(localStorage.getItem(STATE_KEY))) as Partial<PersistedState>;
      if (old.doc) {
        shared = {
          doc: old.doc,
          fileName: old.fileName ?? null,
          handle: old.handle ?? null,
          dirty: old.dirty === true,
          autosave: old.autosave,
          foreign: old.foreign === true,
          claimer: null,
        };
        sharedPending = true;
      }
    }
  } catch {
    /* storage unavailable or unreadable: start fresh */
  }
  if (shared) applyShared(shared);
  if (doc && typeof local.activeSheet === 'string' && doc.sheets.some((s) => s.id === local.activeSheet)) {
    doc.activeSheet = local.activeSheet;
  }
  openHeight = typeof local.height === 'number' ? local.height : DEFAULT_OPEN_PX;
  const m = local.mode;
  mode = !doc ? 'hidden' : m === 'min' || m === 'open' || m === 'max' ? m : 'min';
  isSpeech = !!doc && local.isSpeech === true;
  showTabs = local.showTabs !== false;
  zoom = typeof local.zoom === 'number' ? clampFlowZoom(local.zoom) : 100;
  if (doc) anchor = head = { row: 0, col: firstColumn(doc, activeSheet(doc).side) };
  if (sharedPending) persistNow();
  syncCoflow();
}

function scheduleAutosave(): void {
  if (autosaveTimer !== null) window.clearTimeout(autosaveTimer);
  if (!autosaveOn || !fileHandle) return;
  autosaveTimer = window.setTimeout(() => {
    autosaveTimer = null;
    if (dirty && fileHandle) void saveFlow(false, { quiet: true });
  }, 2000);
}

// ── Files ───────────────────────────────────────────────────────────────────

const XLSX_FILTERS = [{ name: 'Flow (Excel spreadsheet)', extensions: ['xlsx'] }];

function xlsxBytes(): Uint8Array {
  return flowToXlsx(doc!, { aff: settings.get('flowAffColor'), neg: settings.get('flowNegColor') });
}

function defaultFileName(): string {
  const d = new Date();
  const pad = (n: number) => String(n).padStart(2, '0');
  return `Flow ${d.getFullYear()}-${pad(d.getMonth() + 1)}-${pad(d.getDate())}.xlsx`;
}

/** Claim the file for this window, like an open document does. The desktop
 *  app refuses an in-place save to a path no window has claimed (its
 *  changed-on-disk guard), and the claim keeps a second window from opening
 *  the same flow. */
async function claimPath(path: unknown, opts: { inherit?: boolean } = {}): Promise<void> {
  if (typeof path !== 'string' || !path) return;
  try {
    await getElectronHost()?.openPathRegister(path, opts.inherit ? { inherit: true } : undefined);
    claimer = WINDOW_TOKEN;
  } catch {
    /* older desktop builds: saving falls back to Save As */
  }
}

function releasePath(path: unknown): void {
  if (typeof path !== 'string' || !path) return;
  void getElectronHost()?.openPathRelease(path).catch(() => {});
}

export interface RecentFlow {
  path: string;
  name: string;
  at: number;
}

/** Flows this computer opened or saved, newest first (the home screen). */
export function recentFlows(): RecentFlow[] {
  try {
    const raw = JSON.parse(localStorage.getItem(RECENTS_KEY) || '[]') as unknown;
    if (!Array.isArray(raw)) return [];
    return raw.filter(
      (r): r is RecentFlow => !!r && typeof r.path === 'string' && typeof r.name === 'string' && typeof r.at === 'number',
    );
  } catch {
    return [];
  }
}

function noteRecent(path: unknown, name: string | null): void {
  if (typeof path !== 'string' || !path) return;
  try {
    const list = recentFlows().filter((r) => r.path !== path);
    list.unshift({ path, name: name ?? path.split(/[\\/]/).pop() ?? path, at: Date.now() });
    localStorage.setItem(RECENTS_KEY, JSON.stringify(list.slice(0, 12)));
  } catch {
    /* storage unavailable */
  }
}

async function saveFlow(forceDialogArg: boolean, opts: { quiet?: boolean } = {}): Promise<void> {
  let forceDialog = forceDialogArg;
  if (!doc) return;
  if (preset) {
    if (!opts.quiet) await savePresetNow();
    return;
  }
  if (editing) commitEdit();
  const host = getHost();
  const bytes = xlsxBytes();
  if (fileHandle && !forceDialog && foreignFile) {
    if (opts.quiet) return;
    const ok = await confirmDialog(
      `${fileName ?? 'This file'} was made by another app. Saving over it rewrites it as a CardMirror flow, which can drop formatting or formulas it had. Save over it, or save a copy?`,
      { title: 'Flow', okLabel: 'Save over it', cancelLabel: 'Save a copy' },
    );
    if (ok) foreignFile = false;
    else forceDialog = true;
  }
  if (fileHandle && !forceDialog) {
    saveBtn.classList.add('pmd-save-saving');
    try {
      // The window that saves holds the file (its changed-on-disk guard),
      // taking it over from whichever window saved last.
      if (claimer !== WINDOW_TOKEN) await claimPath(fileHandle, { inherit: true });
      await host.saveExisting(fileHandle, bytes);
      dirty = false;
      updateHeader();
      share({ op: 'none' });
      if (!opts.quiet) showToast(`Saved ${fileName ?? 'the flow'}`);
      return;
    } catch (err) {
      if (opts.quiet) {
        console.warn('[flow] autosave failed:', err);
        return;
      }
      // Moved, deleted or changed elsewhere: fall through to Save As.
    } finally {
      saveBtn.classList.remove('pmd-save-saving');
    }
  }
  if (opts.quiet) return;
  const res = await host.saveAs(fileName ?? defaultFileName(), bytes, { filters: XLSX_FILTERS });
  if (!res) return;
  if (res.handle !== fileHandle) releasePath(fileHandle);
  foreignFile = false;
  fileName = res.name;
  fileHandle = res.handle ?? null;
  await claimPath(fileHandle);
  noteRecent(fileHandle, fileName);
  dirty = false;
  updateHeader();
  share({ op: 'none' });
  showToast(`Saved ${fileName}`);
}

async function toggleAutosave(): Promise<void> {
  if (preset) return;
  if (!autosaveOn && !fileHandle) {
    // Like a document: autosave needs a file to save to.
    await saveFlow(true);
    if (!fileHandle) return;
  }
  autosaveOn = !autosaveOn;
  updateHeader();
  share({ op: 'none' });
  if (autosaveOn && dirty) scheduleAutosave();
}

async function renameFlow(typed: string): Promise<void> {
  const name = typed.trim().replace(/\.xlsx$/i, '');
  if (!name || (!fileName && name === UNNAMED)) {
    updateHeader();
    return;
  }
  if (preset) {
    preset.name = name;
    fileName = name;
    updateHeader();
    updatePresetPill();
    return;
  }
  const full = `${name}.xlsx`;
  const host = getElectronHost();
  if (typeof fileHandle === 'string' && host?.renameFile) {
    const res = await host.renameFile(fileHandle, full);
    if (!res.ok) {
      showToast(res.reason === 'exists' ? `There's already a file named ${full} there.` : 'The flow couldn’t be renamed.');
      updateHeader();
      return;
    }
    releasePath(fileHandle);
    fileHandle = res.path;
    await claimPath(fileHandle);
    noteRecent(fileHandle, full);
  }
  // Not saved yet: the name is what Save will suggest.
  fileName = full;
  updateHeader();
  share({ op: 'none' });
}

/** Before the open flow goes away (closed, or replaced): what closing a
 *  document does. Autosave finishes quietly; otherwise unsaved changes get
 *  the same Save / Save As / Discard / Cancel pop-up. False = keep it. */
async function settleUnsaved(): Promise<boolean> {
  if (!doc) return true;
  if (editing) commitEdit();
  if (dirty && autosaveOn && fileHandle) await saveFlow(false, { quiet: true });
  if (!dirty) return true;
  const choice = await deps!.confirmClose(fileName ?? 'Untitled flow');
  if (choice === 'discard') return true;
  if (choice === 'cancel') return false;
  await saveFlow(choice === 'saveAs');
  return !dirty; // a cancelled or failed save keeps it open
}

/** The bar's ×: close the flow, in every window. Its file keeps it. */
async function closeFlow(): Promise<void> {
  if (presetBusy() || !(await settleUnsaved()) || !doc) return;
  if (autosaveTimer !== null) {
    window.clearTimeout(autosaveTimer);
    autosaveTimer = null;
  }
  releasePath(fileHandle);
  leaveSharing();
  doc = null;
  fileName = null;
  fileHandle = null;
  claimer = null;
  dirty = false;
  foreignFile = false;
  isSpeech = false;
  undoStack.length = 0;
  redoStack.length = 0;
  mode = 'hidden';
  closeFlowFind(false);
  applyLayout();
  updateHeader();
  share({ op: 'reset' });
  persistNow();
}

/** Put a flow in the dock (new, opened or moved here) and show it. */
function adopt(next: FlowDoc, name: string | null, handle: unknown, opts: { dirty?: boolean; foreign?: boolean } = {}): void {
  if (editing) cancelEdit();
  // A different flow: this one stops being shared from here.
  leaveSharing();
  if (fileHandle && fileHandle !== handle) releasePath(fileHandle);
  doc = next;
  fileName = name;
  fileHandle = handle ?? null;
  dirty = opts.dirty === true;
  foreignFile = opts.foreign === true;
  autosaveOn = foreignFile ? false : settings.get('flowAutosave');
  undoStack.length = 0;
  redoStack.length = 0;
  claimer = null; // whoever opens it claims it next (loadFlowBytes, saveFlow)
  anchor = head = { row: 0, col: firstColumn(next, activeSheet(next).side) };
  if (mode === 'hidden' || mode === 'min') mode = 'open';
  applyLayout();
  render();
  share({ op: 'reset' });
  // Whatever covers the window (the home screen) gets out of the way.
  window.dispatchEvent(new CustomEvent('pmd-flow-shown'));
  gridEl.focus({ preventScroll: true });
}

/** The speech columns a new flow starts with (Settings → Flow → Other
 *  debate formats); null means policy's. */
function newFlowColumns(): string[] | null {
  return columnsForFormat(settings.get('flowFormat'), settings.get('flowCustomColumns'));
}

/** Start a new flow (home screen, or the Flow button with none open): the
 *  pop-up offers a blank one, the presets, and making a preset. */
export async function newFlow(): Promise<void> {
  if (presetBusy()) return;
  openPresetPicker({
    blank: () => void startFlow(newFlowDoc(settings.get('flowDefaultLayout'), newFlowColumns())),
    use: (p) => void startFlow(cloneDoc(p.doc)),
    create: () => enterPreset(null),
    edit: (p) => enterPreset(p),
  });
}

async function startFlow(next: FlowDoc): Promise<void> {
  if (!(await settleUnsaved())) return;
  adopt(next, null, null);
}

// ── Making a preset ─────────────────────────────────────────────────────────
// The dock shows the preset instead of the flow, in this window only, with a
// pill that stays until it is saved or cancelled. The open flow is set aside
// and comes back afterwards.

interface PresetEdit {
  id: string;
  name: string | null;
  /** The preset as it was, to tell whether Cancel would lose anything. */
  start: string;
  back: { shared: SharedState; undo: UndoEntry[]; redo: UndoEntry[]; mode: DockMode; isSpeech: boolean; sheet: string | undefined; handle: unknown };
}

let preset: PresetEdit | null = null;
let presetPill: HTMLElement | null = null;
let presetPillText: HTMLElement | null = null;

/** A preset is being made: say so, and don't swap the flow out from under it. */
function presetBusy(): boolean {
  if (!preset) return false;
  showToast('Save or cancel the preset first.');
  return true;
}

function enterPreset(from: FlowPreset | null): void {
  if (presetBusy()) return;
  if (!from && loadPresets().length >= MAX_PRESETS) return;
  if (editing) commitEdit();
  session?.localChanged();
  persistNow();
  if (autosaveTimer !== null) {
    window.clearTimeout(autosaveTimer);
    autosaveTimer = null;
  }
  const back = {
    shared: sharedState(),
    undo: undoStack.splice(0),
    redo: redoStack.splice(0),
    mode,
    isSpeech,
    sheet: doc?.activeSheet,
    handle: fileHandle,
  };
  doc = from ? cloneDoc(from.doc) : newFlowDoc(settings.get('flowDefaultLayout'), newFlowColumns());
  preset = { id: from?.id ?? newSheetId(), name: from?.name ?? null, start: JSON.stringify(doc.sheets), back };
  fileName = preset.name;
  fileHandle = null;
  dirty = false;
  autosaveOn = false;
  foreignFile = false;
  isSpeech = false;
  anchor = head = { row: 0, col: firstColumn(doc, activeSheet(doc).side) };
  document.body.classList.add('pmd-flow-preset');
  showPresetPill();
  if (mode === 'hidden' || mode === 'min') mode = 'open';
  applyLayout();
  render();
  window.dispatchEvent(new CustomEvent('pmd-flow-shown'));
  gridEl.focus({ preventScroll: true });
}

function exitPreset(): void {
  if (!preset) return;
  if (editing) cancelEdit();
  const { back } = preset;
  preset = null;
  document.body.classList.remove('pmd-flow-preset');
  presetPill?.remove();
  presetPill = presetPillText = null;
  // Other windows may have changed the flow meanwhile: take the stored one.
  let latest: SharedState = back.shared;
  try {
    const raw = localStorage.getItem(SHARED_KEY);
    if (raw) latest = JSON.parse(raw) as SharedState;
  } catch {
    /* storage unavailable: what was set aside */
  }
  const unchanged = JSON.stringify(latest.doc?.sheets) === JSON.stringify(back.shared.doc?.sheets);
  doc = null;
  applyShared(latest);
  // The desktop host's handle is the path; elsewhere it only lives here.
  if (!fileHandle && latest.fileName === back.shared.fileName) fileHandle = back.handle;
  // A shared flow moved on while the preset was open: the room has the latest.
  if (session) doc = session.snapshot();
  const next = doc as FlowDoc | null;
  if (next && back.sheet && next.sheets.some((s) => s.id === back.sheet)) next.activeSheet = back.sheet;
  undoStack.splice(0, undoStack.length, ...(unchanged ? back.undo : []));
  redoStack.splice(0, redoStack.length, ...(unchanged ? back.redo : []));
  isSpeech = !!next && back.isSpeech;
  mode = next ? back.mode : 'hidden';
  if (next) anchor = head = { row: 0, col: firstColumn(next, activeSheet(next).side) };
  applyLayout();
  if (next) render();
  else updateHeader();
  syncCoflow();
  persistSoon();
  if (dirty) scheduleAutosave();
}

async function savePresetNow(): Promise<void> {
  if (!preset || !doc) return;
  if (editing) commitEdit();
  const name =
    preset.name ??
    (await promptForText({ message: 'Name this preset', initial: `Preset ${loadPresets().length + 1}`, okLabel: 'Save' }))?.trim();
  if (!name || !preset) return;
  if (!savePreset({ id: preset.id, name, doc: cloneDoc(doc) })) {
    showToast('The preset couldn’t be saved.');
    return;
  }
  exitPreset();
  showToast(`Saved the preset “${name}”`);
}

async function cancelPreset(): Promise<void> {
  if (!preset || !doc) return;
  if (editing) commitEdit();
  if (JSON.stringify(doc.sheets) !== preset.start) {
    const ok = await confirmDialog('Discard the changes to this preset?', {
      title: 'Flow preset',
      okLabel: 'Discard',
      cancelLabel: 'Keep editing',
    });
    if (!ok) return;
  }
  exitPreset();
}

function showPresetPill(): void {
  presetPill = el('div', 'pmd-flow-preset-pill');
  presetPill.setAttribute('role', 'status');
  presetPillText = el('span', 'pmd-flow-preset-text');
  const save = el('button', 'pmd-file-tool-btn pmd-file-tool-btn-primary pmd-flow-preset-save', 'Save preset');
  const cancel = el('button', 'pmd-route-cancel pmd-flow-preset-cancel', 'Cancel');
  for (const [b, run] of [[save, savePresetNow], [cancel, cancelPreset]] as const) {
    b.type = 'button';
    b.addEventListener('mousedown', (e) => e.preventDefault());
    b.addEventListener('click', () => void run());
  }
  presetPill.append(presetPillText, cancel, save);
  document.body.appendChild(presetPill);
  updatePresetPill();
}

function updatePresetPill(): void {
  if (!presetPillText || !preset) return;
  presetPillText.textContent = preset.name ? `You’re editing the preset “${preset.name}”` : 'You’re making a flow preset';
}

/** Pick an .xlsx and open it as the flow. */
export async function openFlow(): Promise<void> {
  if (presetBusy()) return;
  if (!(await settleUnsaved())) return;
  const file = await getHost().openFile({ filters: XLSX_FILTERS });
  if (!file) return;
  await loadFlowBytes(file.bytes, file.name, file.handle ?? null);
}

/** Open the flow at `path` (Search Everything, the home screen). */
export async function openFlowFromPath(path: string): Promise<void> {
  if (presetBusy()) return;
  if (typeof fileHandle === 'string' && fileHandle === path && doc) {
    if (mode === 'hidden' || mode === 'min') setMode('open');
    gridEl.focus({ preventScroll: true });
    return;
  }
  if (!(await settleUnsaved())) return;
  const host = getElectronHost();
  const file = host?.readFlowAtPath ? await host.readFlowAtPath(path).catch(() => null) : null;
  if (!file) {
    showToast('That flow couldn’t be opened. It may have moved, or it is outside your search folders.');
    return;
  }
  await loadFlowBytes(file.bytes, file.name, file.handle);
}

async function loadFlowBytes(bytes: Uint8Array, name: string, handle: unknown): Promise<void> {
  try {
    const next = xlsxToFlow(bytes);
    adopt(next, name, handle, { foreign: !isCardMirrorXlsx(bytes) });
    await claimPath(handle);
    noteRecent(handle, name);
  } catch (err) {
    showToast(err instanceof FlowXlsxError ? err.message : 'That file couldn’t be opened as a flow.');
  }
}

// ── Sheets (tabs) ───────────────────────────────────────────────────────────

function selectSheet(id: string): void {
  if (!doc || doc.activeSheet === id) return;
  if (editing) commitEdit();
  doc.activeSheet = id;
  anchor = head = { row: 0, col: firstColumn(doc, activeSheet(doc).side) };
  persistSoon();
  render();
}

function stepSheet(delta: 1 | -1): void {
  if (!doc) return;
  const i = doc.sheets.findIndex((s) => s.id === doc!.activeSheet);
  const next = doc.sheets[(i + delta + doc.sheets.length) % doc.sheets.length];
  if (next) selectSheet(next.id);
}

function addSheet(side: FlowSide): void {
  if (!doc) return;
  const sheet = makeSheet(nextSheetName(doc, side), side);
  change(() => {
    // Aff tabs go after the last aff tab, neg tabs at the end.
    if (side === 'aff') {
      let at = 0;
      doc!.sheets.forEach((s, i) => {
        if (s.side === 'aff') at = i + 1;
      });
      doc!.sheets.splice(at, 0, sheet);
    } else {
      doc!.sheets.push(sheet);
    }
    doc!.activeSheet = sheet.id;
  });
  anchor = head = { row: 0, col: firstColumn(doc!, side) };
  render();
}

function renameSheet(id: string, typed: string): void {
  if (!doc) return;
  const sheet = getSheet(doc, id);
  const name = typed.trim();
  if (!sheet || !name || name === sheet.name) return;
  change(() => {
    sheet.name = uniqueSheetName({ ...doc!, sheets: doc!.sheets.filter((s) => s.id !== id) }, name);
  });
}

async function deleteSheet(id: string): Promise<void> {
  if (!doc || doc.sheets.length <= 1) {
    showToast('A flow needs at least one tab.');
    return;
  }
  const sheet = getSheet(doc, id);
  if (!sheet) return;
  if (Object.keys(sheet.cells).length > 0) {
    const ok = await confirmDialog(`Delete the tab “${sheet.name}” and everything on it? ⌘Z brings it back.`, {
      title: 'Flow',
      okLabel: 'Delete',
    });
    if (!ok) return;
  }
  change(() => {
    const i = doc!.sheets.findIndex((s) => s.id === id);
    doc!.sheets.splice(i, 1);
    if (doc!.activeSheet === id) doc!.activeSheet = doc!.sheets[Math.max(0, i - 1)]!.id;
  });
}

function moveSheet(id: string, toIndex: number): void {
  if (!doc) return;
  const from = doc.sheets.findIndex((s) => s.id === id);
  if (from < 0) return;
  const to = Math.max(0, Math.min(doc.sheets.length - 1, toIndex));
  if (from === to) return;
  change(() => {
    const [s] = doc!.sheets.splice(from, 1);
    doc!.sheets.splice(to, 0, s!);
  });
}

function setSheetSide(id: string, side: FlowSide): void {
  const sheet = doc && getSheet(doc, id);
  if (!sheet || sheet.side === side) return;
  change(() => {
    sheet.side = side;
  });
}


/** How far (px) a tab has to be pulled before it moves, so a click with a
 *  shaky hand doesn't reorder the tabs. */
const TAB_DRAG_PX = 12;

function onTabMouseDown(id: string, e: MouseEvent): void {
  if (e.button !== 0 || (e.target as Element).closest('input')) return;
  // Keep focus in the grid: the tab list belongs to it.
  e.preventDefault();
  selectSheet(id);
  gridEl.focus({ preventScroll: true });
  const startY = e.clientY;
  let dragging = false;
  let to = -1;
  const rows = (): HTMLElement[] => Array.from(tabsListEl.querySelectorAll<HTMLElement>('.pmd-flow-tab'));
  const move = (ev: MouseEvent): void => {
    if (!dragging && Math.abs(ev.clientY - startY) < TAB_DRAG_PX) return;
    dragging = true;
    const list = rows();
    const from = list.findIndex((r) => r.dataset['id'] === id);
    // A neighbour gives way once the pointer is past its middle.
    to = from;
    list.forEach((r, i) => {
      const box = r.getBoundingClientRect();
      const mid = box.top + box.height / 2;
      if (i < from && ev.clientY < mid) to = Math.min(to, i);
      if (i > from && ev.clientY > mid) to = Math.max(to, i);
    });
    list.forEach((r, i) => {
      r.classList.toggle('is-dragged', i === from);
      r.classList.toggle('is-drop-before', i === to && to < from);
      r.classList.toggle('is-drop-after', i === to && to > from);
    });
  };
  const up = (): void => {
    window.removeEventListener('mousemove', move);
    window.removeEventListener('mouseup', up);
    if (!dragging) return;
    for (const r of rows()) r.classList.remove('is-dragged', 'is-drop-before', 'is-drop-after');
    moveSheet(id, to);
  };
  window.addEventListener('mousemove', move);
  window.addEventListener('mouseup', up);
}

function renderTabs(): void {
  if (!doc) return;
  // A name being typed isn't pulled out from under the cursor.
  if (tabsListEl.querySelector('[data-renaming="true"]')) return;
  tabsListEl.replaceChildren();
  for (const s of doc.sheets) {
    const row = el('div', `pmd-flow-tab pmd-flow-${s.side}`);
    row.setAttribute('role', 'option');
    row.setAttribute('aria-selected', s.id === doc.activeSheet ? 'true' : 'false');
    row.dataset['id'] = s.id;
    // The dot is filled when the tab has writing on it, hollow when empty.
    const written = Object.values(s.cells).some((c) => c.text);
    row.appendChild(el('span', `pmd-flow-tab-dot${written ? '' : ' is-empty'}`));
    const name = el('span', 'pmd-flow-tab-name', s.name);
    row.appendChild(name);
    installInlineRename(name, {
      currentName: () => s.name,
      commit: (typed) => {
        renameSheet(s.id, typed);
        gridEl.focus({ preventScroll: true });
      },
      restore: () => {
        name.textContent = s.name;
        queueMicrotask(renderTabs);
      },
    });
    const rename = (): void => {
      name.dispatchEvent(new MouseEvent('dblclick'));
    };
    row.addEventListener('mousedown', (e) => onTabMouseDown(s.id, e));
    row.addEventListener('dblclick', (e) => {
      if (!(e.target as Element).closest('.pmd-flow-tab-name')) rename();
    });
    row.addEventListener('contextmenu', (e) => {
      e.preventDefault();
      showMenu(e.clientX, e.clientY, [
        { label: 'Rename', run: () => tabsListEl.querySelector(`[data-id="${s.id}"] .pmd-flow-tab-name`)?.dispatchEvent(new MouseEvent('dblclick')) },
        { label: s.side === 'aff' ? 'Make it a neg tab' : 'Make it an aff tab', run: () => setSheetSide(s.id, s.side === 'aff' ? 'neg' : 'aff') },
        { label: 'Delete tab', run: () => void deleteSheet(s.id), danger: true },
      ]);
    });
    tabsListEl.appendChild(row);
  }
}

// ── Selection ───────────────────────────────────────────────────────────────

function selRange(): CellRange {
  return normRange(anchor, head);
}

function clampSelection(): void {
  if (!doc) return;
  const sheet = activeSheet(doc);
  const fix = (p: CellPos): CellPos => ({
    row: Math.max(0, Math.min(sheet.rows - 1, p.row)),
    col: Math.max(0, Math.min(flowColumns(doc).length - 1, p.col)),
  });
  anchor = fix(anchor);
  head = fix(head);
}

function moveTo(p: CellPos, extend: boolean): void {
  if (!doc) return;
  const sheet = activeSheet(doc);
  const row = Math.max(0, p.row);
  // Walking off the bottom grows the sheet.
  if (row >= sheet.rows - 2 && sheet.rows < MAX_ROWS) {
    sheet.rows = Math.min(MAX_ROWS, sheet.rows + 20);
    head = { row, col: Math.max(0, Math.min(flowColumns(doc).length - 1, p.col)) };
    if (!extend) anchor = head;
    render();
  } else {
    head = { row, col: Math.max(0, Math.min(flowColumns(doc).length - 1, p.col)) };
    if (!extend) anchor = head;
    clampSelection();
    paintSelection();
  }
  scrollCellIntoView(head);
}

function cellEl(row: number, col: number): HTMLElement | null {
  return gridEl.querySelector<HTMLElement>(`.pmd-flow-cell[data-r="${row}"][data-c="${col}"]`);
}

function paintSelection(): void {
  const range = selRange();
  for (const e of gridEl.querySelectorAll<HTMLElement>('.pmd-flow-cell.is-sel, .pmd-flow-cell.is-head')) {
    e.classList.remove('is-sel', 'is-head');
  }
  for (let r = range.r1; r <= range.r2; r++) {
    for (let c = range.c1; c <= range.c2; c++) cellEl(r, c)?.classList.add('is-sel');
  }
  cellEl(head.row, head.col)?.classList.add('is-head');
  if (doc && !preset) session?.setCursor(doc.activeSheet, head.row, head.col);
  for (const h of gridEl.querySelectorAll<HTMLElement>('.pmd-flow-colhead')) {
    h.classList.toggle('is-active', Number(h.dataset['c']) === head.col);
  }
}

function scrollCellIntoView(p: CellPos): void {
  const e = cellEl(p.row, p.col);
  if (!e) return;
  const header = gridEl.querySelector<HTMLElement>('.pmd-flow-colhead');
  const headerH = header?.offsetHeight ?? 0;
  const sr = scrollEl.getBoundingClientRect();
  const er = e.getBoundingClientRect();
  if (er.top < sr.top + headerH) scrollEl.scrollTop -= sr.top + headerH - er.top;
  else if (er.bottom > sr.bottom) scrollEl.scrollTop += er.bottom - sr.bottom;
  if (er.left < sr.left) scrollEl.scrollLeft -= sr.left - er.left;
  else if (er.right > sr.right) scrollEl.scrollLeft += er.right - sr.right;
}

// ── Rendering ───────────────────────────────────────────────────────────────

/** What the cell lines were last worked out for. */
let linesFor = '';

/** Pick the lines between cells for the colors in use (flow-lines.ts). */
function applyLineColors(): void {
  const aff = settings.get('flowAffColor');
  const neg = settings.get('flowNegColor');
  const bg = getComputedStyle(document.documentElement).getPropertyValue('--pmd-c-bg');
  const key = `${aff}|${neg}|${bg}`;
  if (key === linesFor) return;
  linesFor = key;
  const lines = flowLineColors(aff, neg, bg);
  const set = (name: string, value: string | undefined): void => {
    if (value) dockEl.style.setProperty(name, value);
    else dockEl.style.removeProperty(name);
  };
  set('--pmd-flow-line-aff', lines?.affRow);
  set('--pmd-flow-line-neg', lines?.negRow);
  set('--pmd-flow-line-col', lines?.col);
  set('--pmd-flow-line-head', lines?.head);
}

function applyAppearance(): void {
  applyLineColors();
  const s = dockEl.style;
  s.setProperty('--pmd-flow-aff', settings.get('flowAffColor'));
  s.setProperty('--pmd-flow-neg', settings.get('flowNegColor'));
  s.setProperty('--pmd-flow-font-size', `${(settings.get('flowFontSize') * zoom) / 100}px`);
  s.setProperty('--pmd-flow-row-h', `${(settings.get('flowRowHeight') * zoom) / 100}px`);
  dockEl.dataset['typeface'] = settings.get('flowTypeface');
  tabsEl.style.setProperty('--pmd-flow-aff', settings.get('flowAffColor'));
  tabsEl.style.setProperty('--pmd-flow-neg', settings.get('flowNegColor'));
}

function render(): void {
  if (!doc) return;
  const keepScroll = { top: scrollEl.scrollTop, left: scrollEl.scrollLeft };
  // What is being typed keeps its caret when the grid is redrawn (someone
  // else's edit arriving, a send landing).
  const caret = editing ? { start: editing.ta.selectionStart, end: editing.ta.selectionEnd } : null;
  const sheet = activeSheet(doc);
  const numbers = settings.get('flowRowNumbers');
  // A neg tab starts in the 1NC, so its 1AC column is dimmed. Only in a
  // policy flow: in Public Forum either side can speak first.
  const dimFirst = sheet.side === 'neg' && !doc.columns;
  const columns = flowColumns(doc);
  gridEl.style.setProperty('--pmd-flow-cols', String(columns.length));
  const frag = document.createDocumentFragment();
  if (numbers) frag.appendChild(el('div', 'pmd-flow-corner'));
  columns.forEach((name, c) => {
    const h = el('div', `pmd-flow-colhead ${isAffColumn(c, columns) ? 'pmd-flow-aff' : 'pmd-flow-neg'}`);
    h.dataset['c'] = String(c);
    if (dimFirst && c === 0) h.classList.add('is-unused');
    h.appendChild(el('span', 'pmd-flow-colname', name));
    frag.appendChild(h);
  });
  for (let r = 0; r < sheet.rows; r++) {
    if (numbers) frag.appendChild(el('div', 'pmd-flow-rownum', String(r + 1)));
    for (let c = 0; c < columns.length; c++) {
      const cell = getCell(sheet, r, c);
      const d = el('div', `pmd-flow-cell ${isAffColumn(c, columns) ? 'pmd-flow-aff' : 'pmd-flow-neg'}`);
      d.dataset['r'] = String(r);
      d.dataset['c'] = String(c);
      if (dimFirst && c === 0) d.classList.add('is-unused');
      if (cell) {
        d.textContent = cell.text;
        if (cell.bold) d.classList.add('m-b');
        if (cell.italic) d.classList.add('m-i');
        if (cell.underline) d.classList.add('m-u');
        if (cell.dunder) d.classList.add('m-uu');
        if (cell.strike) d.classList.add('m-s');
        if (cell.indent) d.style.setProperty('--pmd-flow-indent', String(cell.indent));
        if (cell.src) {
          d.classList.add('has-src');
        }
      }
      frag.appendChild(d);
    }
  }
  gridEl.classList.toggle('has-numbers', numbers);
  gridEl.replaceChildren(frag);
  hideCellControls();
  updateAddRows(sheet);
  if (editing) {
    // A re-render mid-edit (a send landing) puts the editor back.
    const host = cellEl(editing.row, editing.col);
    if (host) {
      host.textContent = '';
      host.appendChild(editing.ta);
      host.classList.add('is-editing');
      host.style.setProperty('--pmd-flow-indent', String(editing.indent));
      editing.ta.focus({ preventScroll: true });
      if (caret) editing.ta.setSelectionRange(caret.start, caret.end);
    }
  }
  scrollEl.scrollTop = keepScroll.top;
  scrollEl.scrollLeft = keepScroll.left;
  paintSelection();
  drawArrows();
  updateHeader();
  if (!tabsEl.hidden) renderTabs();
  paintPeers();
  refreshFlowFind();
}

function updateHeader(): void {
  if (nameEl.dataset['renaming'] !== 'true') {
    nameEl.textContent = fileName ? fileName.replace(/\.xlsx$/i, '') : preset ? 'New preset' : UNNAMED;
  }
  tabNameEl.textContent = doc ? activeSheet(doc).name : '';
  const first = pfFirstSide(doc?.columns);
  orderBtn.hidden = !first;
  if (first) {
    orderBtn.textContent = first === 'aff' ? 'Aff first' : 'Neg first';
    orderBtn.title = `${first === 'aff' ? 'Aff' : 'Neg'} speaks first: click to switch to ${first === 'aff' ? 'neg' : 'aff'} first`;
    orderBtn.setAttribute('aria-label', orderBtn.title);
  }
  speechChip.setState(isSpeech);
  // No hover text on the flow's mic.
  speechChip.el.removeAttribute('title');
  barEl.classList.toggle('pmd-pane-speech', isSpeech);
  dockEl.classList.toggle('is-speech', isSpeech);
  saveBtn.classList.toggle('pmd-flow-unsaved', dirty);
  saveBtn.title = preset ? 'Save preset (⌘S)' : dirty ? 'Save the flow (⌘S): it has unsaved changes' : fileName && fileHandle ? `Saved: ${fileName}` : 'Save the flow (⌘S)';
  const effective = autosaveOn && !!fileHandle;
  autosaveBtn.setAttribute('aria-pressed', autosaveOn ? 'true' : 'false');
  autosaveBtn.dataset['autosaveEffective'] = effective ? 'true' : 'false';
  autosaveBtn.title = !autosaveOn
    ? 'Autosave is off: click to turn it on'
    : fileHandle
      ? 'Autosave is on: the flow saves itself after each change'
      : 'Autosave is on, once the flow has been saved to a file';
  navBtn.setAttribute('aria-pressed', showTabs ? 'true' : 'false');
  navBtn.title = showTabs ? 'Stop showing the flow’s tabs in the outline' : 'Show the flow’s tabs in the outline';
}

// ── Arrows ──────────────────────────────────────────────────────────────────

const SVG_NS = 'http://www.w3.org/2000/svg';

function svgEl<K extends keyof SVGElementTagNameMap>(tag: K, attrs: Record<string, string | number>): SVGElementTagNameMap[K] {
  const e = document.createElementNS(SVG_NS, tag);
  for (const [k, v] of Object.entries(attrs)) e.setAttribute(k, String(v));
  return e;
}

function toggleDrawMode(): void {
  if (!doc) return;
  if (editing) commitEdit();
  drawMode = !drawMode;
  drawStart = null;
  drawCursor = null;
  dockEl.classList.toggle('is-drawing', drawMode);
  formatPanel?.querySelector('.pmd-flow-arrow-btn')?.setAttribute('aria-pressed', drawMode ? 'true' : 'false');
  if (drawMode) showToast('Click where the arrow starts, then where it ends. Esc cancels.');
  drawArrows();
  gridEl.focus({ preventScroll: true });
}

function contentPoint(e: MouseEvent): { x: number; y: number; fx: number; fy: number } {
  const r = contentEl.getBoundingClientRect();
  const x = e.clientX - r.left;
  const y = e.clientY - r.top;
  return { x, y, fx: r.width ? Math.min(1, Math.max(0, x / r.width)) : 0, fy: r.height ? Math.min(1, Math.max(0, y / r.height)) : 0 };
}

function drawClick(e: MouseEvent): void {
  if (!doc) return;
  const p = contentPoint(e);
  if (!drawStart) {
    drawStart = { fx: p.fx, fy: p.fy };
    drawCursor = { x: p.x, y: p.y };
    drawArrows();
    return;
  }
  const start = drawStart;
  const sheet = activeSheet(doc);
  // A click on the start point again makes no line.
  const r = contentEl.getBoundingClientRect();
  if (Math.hypot((p.fx - start.fx) * r.width, (p.fy - start.fy) * r.height) > 6) {
    const arrow: FlowArrow = { id: newSheetId(), fx1: start.fx, fy1: start.fy, fx2: p.fx, fy2: p.fy };
    change(() => {
      sheet.arrows.push(arrow);
    });
  }
  toggleDrawMode();
}

function deleteArrow(id: string): void {
  if (!doc) return;
  const sheet = activeSheet(doc);
  change(() => {
    sheet.arrows = sheet.arrows.filter((a) => a.id !== id);
  });
  hoveredArrow = null;
}

function drawArrows(): void {
  if (!doc || !arrowsSvg) return;
  const sheet = activeSheet(doc);
  const w = contentEl.clientWidth;
  const h = contentEl.clientHeight;
  arrowsSvg.setAttribute('viewBox', `0 0 ${w} ${h}`);
  arrowsSvg.setAttribute('width', String(w));
  arrowsSvg.setAttribute('height', String(h));
  arrowsSvg.replaceChildren();
  const defs = svgEl('defs', {});
  const marker = svgEl('marker', { id: 'pmd-flow-arrowhead', markerWidth: 9, markerHeight: 9, refX: 7, refY: 3, orient: 'auto' });
  marker.appendChild(svgEl('path', { d: 'M0,0 L7,3 L0,6 Z', class: 'pmd-flow-arrowhead' }));
  defs.appendChild(marker);
  arrowsSvg.appendChild(defs);
  for (const a of sheet.arrows) {
    const x1 = a.fx1 * w, y1 = a.fy1 * h, x2 = a.fx2 * w, y2 = a.fy2 * h;
    const d = `M ${x1} ${y1} L ${x2} ${y2}`;
    const g = svgEl('g', {});
    const hov = hoveredArrow === a.id;
    g.appendChild(svgEl('path', { d, class: `pmd-flow-arrow${hov ? ' is-hover' : ''}`, 'marker-end': 'url(#pmd-flow-arrowhead)' }));
    // A wide invisible line to hover; the × at its middle removes it.
    const hit = svgEl('path', { d, class: 'pmd-flow-arrow-hit' });
    hit.addEventListener('mouseenter', () => {
      hoveredArrow = a.id;
      drawArrows();
    });
    g.appendChild(hit);
    if (hov) {
      const del = svgEl('g', { class: 'pmd-flow-arrow-del' });
      const mx = (x1 + x2) / 2, my = (y1 + y2) / 2;
      const title = svgEl('title', {});
      title.textContent = 'Remove arrow';
      del.appendChild(title);
      del.appendChild(svgEl('circle', { cx: mx, cy: my, r: 9 }));
      const t = svgEl('text', { x: mx, y: my + 4, 'text-anchor': 'middle' });
      t.textContent = '×';
      del.appendChild(t);
      del.addEventListener('mousedown', (e) => e.preventDefault());
      del.addEventListener('click', (e) => {
        e.stopPropagation();
        deleteArrow(a.id);
      });
      del.addEventListener('mouseleave', () => {
        hoveredArrow = null;
        drawArrows();
      });
      g.appendChild(del);
      g.addEventListener('mouseleave', (e) => {
        if (del.contains(e.relatedTarget as Node)) return;
        hoveredArrow = null;
        drawArrows();
      });
    }
    arrowsSvg.appendChild(g);
  }
  if (drawMode && drawStart && drawCursor) {
    arrowsSvg.appendChild(svgEl('path', {
      d: `M ${drawStart.fx * w} ${drawStart.fy * h} L ${drawCursor.x} ${drawCursor.y}`,
      class: 'pmd-flow-arrow is-preview',
      'marker-end': 'url(#pmd-flow-arrowhead)',
    }));
  }
}

// ── Editing ─────────────────────────────────────────────────────────────────

function beginEdit(initial: string | null): void {
  if (!doc) return;
  if (editing) commitEdit();
  const sheet = activeSheet(doc);
  anchor = head;
  paintSelection();
  const { row, col } = head;
  const host = cellEl(row, col);
  if (!host) return;
  const had = getCell(sheet, row, col);
  const original = had?.text ?? '';
  // Something new under a hat starts indented.
  const indent = had?.text ? (had.indent ?? 0) : underHat(sheet, row, col) ? Math.max(1, had?.indent ?? 0) : (had?.indent ?? 0);
  const ta = el('textarea', 'pmd-flow-editor');
  // One line, not the textarea's default two: two made the row grow taller
  // the moment a cell was clicked into. `grow` adds lines as text wraps.
  ta.rows = 1;
  ta.spellcheck = true;
  // Typing on a selected cell adds to it rather than wiping it (a stray key
  // must never erase a written argument).
  ta.value = initial === null ? original : original ? `${original} ${initial}`.replace(/ {2,}$/, ' ') : initial;
  host.textContent = '';
  host.classList.add('is-editing');
  host.appendChild(ta);
  host.style.setProperty('--pmd-flow-indent', String(indent));
  editing = { row, col, ta, typed: initial !== null, original, indent, hadIndent: had?.indent ?? 0 };
  const grow = (): void => {
    ta.style.height = 'auto';
    ta.style.height = `${ta.scrollHeight}px`;
  };
  ta.addEventListener('input', grow);
  ta.addEventListener('keydown', onEditorKey);
  ta.addEventListener('blur', () => {
    // Blur from a click elsewhere commits (a re-render's detach doesn't).
    if (editing?.ta === ta && !ta.isConnected) return;
    if (editing?.ta === ta) commitEdit();
  });
  ta.focus({ preventScroll: true });
  ta.setSelectionRange(ta.value.length, ta.value.length);
  grow();
}

function commitEdit(): void {
  if (!editing || !doc) return;
  const { row, col, ta, original, indent, hadIndent } = editing;
  editing = null;
  const text = ta.value.replace(/\s+$/, '');
  if (text !== original || (text && indent !== hadIndent)) {
    const sheet = activeSheet(doc);
    change(() => {
      setCellText(sheet, row, col, text);
      const cell = getCell(sheet, row, col);
      if (!cell || !text) return;
      if (indent) cell.indent = indent;
      else delete cell.indent;
    });
  } else {
    render();
  }
}

function cancelEdit(): void {
  if (!editing) return;
  editing = null;
  render();
}

function onEditorKey(e: KeyboardEvent): void {
  if (!editing) return;
  e.stopPropagation();
  const mod = e.metaKey || e.ctrlKey;
  if (e.key === 'Escape') {
    e.preventDefault();
    cancelEdit();
    gridEl.focus({ preventScroll: true });
    return;
  }
  if (e.key === 'Enter' && !e.shiftKey && !e.altKey && !mod) {
    e.preventDefault();
    const { row, col } = editing;
    commitEdit();
    gridEl.focus({ preventScroll: true });
    moveTo({ row: row + 1, col }, false);
    return;
  }
  const atStart = editing.ta.selectionStart === 0 && editing.ta.selectionEnd === 0;
  const setIndent = (n: number): void => {
    editing!.indent = n;
    editing!.ta.parentElement?.style.setProperty('--pmd-flow-indent', String(n));
  };
  // Backspace at the start takes the indent off; Tab there puts it back.
  if (e.key === 'Backspace' && atStart && editing.indent > 0 && !mod) {
    e.preventDefault();
    setIndent(editing.indent - 1);
    return;
  }
  if (e.key === 'Tab' && !e.shiftKey && atStart && editing.indent === 0 && underHat(activeSheet(doc!), editing.row, editing.col)) {
    e.preventDefault();
    setIndent(1);
    return;
  }
  if (e.key === 'Tab') {
    e.preventDefault();
    const { row, col } = editing;
    commitEdit();
    gridEl.focus({ preventScroll: true });
    moveTo({ row, col: col + (e.shiftKey ? -1 : 1) }, false);
    return;
  }
  if ((e.key === 'ArrowUp' || e.key === 'ArrowDown') && editing.typed && !e.shiftKey && !mod) {
    // Started by typing (not F2/double-click): arrows leave the cell, like a
    // spreadsheet's enter mode.
    e.preventDefault();
    const { row, col } = editing;
    commitEdit();
    gridEl.focus({ preventScroll: true });
    moveTo({ row: row + (e.key === 'ArrowUp' ? -1 : 1), col }, false);
    return;
  }
  if (mod && !e.shiftKey && e.key.toLowerCase() === 'f') {
    e.preventDefault();
    commitEdit();
    findInThisFlow();
    return;
  }
  if (mod && e.key.toLowerCase() === 's') {
    e.preventDefault();
    commitEdit();
    void saveFlow(e.shiftKey);
    gridEl.focus({ preventScroll: true });
    return;
  }
  // Ribbon chords (F-keys, ⌘-anything bound) must not reach the document
  // behind the flow. The textarea is a native field, so the window handler
  // already skips view commands; nothing more to do.
}

// ── Grid keyboard ───────────────────────────────────────────────────────────

/** Ribbon commands a key still reaches while the flow has focus: they act
 *  on the app, not on a document. */
const PASS_THROUGH = new Set([
  'newDocument',
  'openFile',
  'openQuickCardSearch',
  'openShortcutsReference',
  'zoomIn',
  'zoomOut',
  'zoomReset',
  'toggleNavPane',
  'goHome',
  'newSpeechDocument',
  'resetDefaultColors',
  'closeDocOrWindow',
  'switchWindow',
  'cycleDocNext',
  'cycleDocPrev',
  'toggleSlotExpand',
  'hideSlot',
  'revealAllSlots',
  'manageQuickCards',
  'collabStartSession',
  'collabJoinSession',
  'collabCopyShareCode',
  'collabCopyInviteLink',
  'collabInviteStarred',
  'collabEndSession',
  'sharedTimerLeave',
  'openDevConsole',
  'showPerformanceStats',
  'timerStartPause',
  'timerStartAffPrep',
  'timerStartNegPrep',
  'timerReset',
  'timerToggleVisible',
  'cycleTimerPreset',
]);

/** Verbatim style keys, mapped onto the flow's styles while it has focus:
 *  a hat is bold and double underlined, a block bold and underlined (as
 *  sends arrive), a tag or pocket bold. */
const STYLE_COMMANDS: Record<string, FlowMark | 'clear' | 'hat' | 'block'> = {
  setPocket: 'bold',
  setHat: 'hat',
  setBlock: 'block',
  setTag: 'bold',
  applyUnderline: 'underline',
  applyEmphasis: 'bold',
  bold: 'bold',
  italic: 'italic',
  clearToNormal: 'clear',
};

function onGridKey(e: KeyboardEvent): void {
  if (!doc || editing) return;
  const mod = e.metaKey || e.ctrlKey;
  const key = e.key;
  const handled = (): void => {
    e.preventDefault();
    e.stopPropagation();
  };
  const sheet = activeSheet(doc);

  // Our own chords first.
  if (mod && !e.altKey) {
    const k = key.toLowerCase();
    if (k === 'z') {
      handled();
      if (e.shiftKey) redo();
      else undo();
      return;
    }
    if (k === 'y') {
      handled();
      redo();
      return;
    }
    if (k === 's') {
      handled();
      void saveFlow(e.shiftKey);
      return;
    }
    if (k === 'o' && e.shiftKey) {
      handled();
      void openFlow();
      return;
    }
    if (k === 'b' || k === 'i' || (k === 'u' && !e.shiftKey)) {
      handled();
      runMark(k === 'b' ? 'bold' : k === 'i' ? 'italic' : 'underline');
      return;
    }
    if (k === 'u' && e.shiftKey) {
      handled();
      runMark('dunder');
      return;
    }
    if (k === 'x' && e.shiftKey) {
      handled();
      runMark('strike');
      return;
    }
    if (k === 'l') {
      handled();
      toggleDrawMode();
      return;
    }
    if (k === 'f' && !e.shiftKey) {
      handled();
      findInThisFlow();
      return;
    }
    if (k === 'j') {
      handled();
      jumpFrom(head);
      return;
    }
    if (k === 'a') {
      handled();
      anchor = { row: 0, col: 0 };
      head = { row: sheet.rows - 1, col: flowColumns(doc).length - 1 };
      paintSelection();
      return;
    }
    if (k === 'c' || k === 'x') {
      handled();
      const text = rangeToTsv(sheet, selRange());
      void navigator.clipboard.writeText(text).catch(() => showToast('Couldn’t copy.'));
      if (k === 'x') change(() => clearRange(sheet, selRange()));
      return;
    }
    if (k === 'v') {
      handled();
      void navigator.clipboard
        .readText()
        .then((text) => {
          if (!text) return;
          change(() => {
            const r = pasteTsv(activeSheet(doc!), selRange().r1 === head.row ? head : { row: selRange().r1, col: selRange().c1 }, text, flowColumns(doc).length);
            if (r) {
              anchor = { row: r.r1, col: r.c1 };
              head = { row: r.r2, col: r.c2 };
            }
          });
        })
        .catch(() => showToast('Couldn’t read the clipboard.'));
      return;
    }
    if (key === '[' || key === ']') {
      handled();
      stepSheet(key === ']' ? 1 : -1);
      return;
    }
    if (key === 'Enter' && e.shiftKey) {
      handled();
      change(() => insertRows(sheet, selRange().r1, selRange().r2 - selRange().r1 + 1));
      return;
    }
    if (key === 'Enter') {
      handled();
      insertCellAtSelection();
      return;
    }
    if ((key === 'Backspace' || key === 'Delete') && e.shiftKey) {
      handled();
      const r = selRange();
      change(() => deleteRows(sheet, r.r1, r.r2));
      return;
    }
    if (key === 'Backspace' || key === 'Delete') {
      handled();
      const r = selRange();
      change(() => deleteCells(sheet, r));
      return;
    }
    if ((key === 'ArrowUp' || key === 'ArrowDown') && !e.shiftKey) {
      handled();
      moveSelection(key === 'ArrowUp' ? -1 : 1);
      return;
    }
  }
  if (mod && e.altKey && (key === ']' || key === '[' || e.code === 'BracketRight' || e.code === 'BracketLeft')) {
    handled();
    const right = key === ']' || e.code === 'BracketRight';
    change(() => shiftIndent(sheet, selRange(), right ? 1 : -1));
    return;
  }

  // Ribbon-bound keys (F-keys, rebinds): styles apply to the flow; app-level
  // ones pass through; everything else would act on the hidden document, so
  // swallow it.
  if (mod || e.altKey || /^F\d+$/.test(key)) {
    const cmd = ribbonCommandForKey(ribbonKeyStringFor(e), settings.get('ribbonKeyOverrides'));
    if (cmd) {
      if (PASS_THROUGH.has(cmd)) return;
      handled();
      const style = STYLE_COMMANDS[cmd];
      if (style === 'hat' || style === 'block') runHeading(style === 'hat' ? 'dunder' : 'underline');
      else if (style) runMark(style === 'clear' ? null : style);
      else if (cmd === 'markActiveAsSpeech') setSpeech(!isSpeech);
      else if (cmd === 'saveAs') void saveFlow(true);
      return;
    }
  }

  switch (key) {
    case 'ArrowUp':
      handled();
      moveTo({ row: head.row - 1, col: head.col }, e.shiftKey);
      return;
    case 'ArrowDown':
      handled();
      moveTo({ row: head.row + 1, col: head.col }, e.shiftKey);
      return;
    case 'ArrowLeft':
      handled();
      moveTo({ row: head.row, col: head.col - 1 }, e.shiftKey);
      return;
    case 'ArrowRight':
      handled();
      moveTo({ row: head.row, col: head.col + 1 }, e.shiftKey);
      return;
    case 'Tab': {
      handled();
      const here = getCell(sheet, head.row, head.col);
      if (!e.shiftKey && here?.text && !here.indent && !here.dunder && underHat(sheet, head.row, head.col)) {
        change(() => { here.indent = 1; });
        return;
      }
      moveTo({ row: head.row, col: head.col + (e.shiftKey ? -1 : 1) }, false);
      return;
    }
    case 'Home':
      handled();
      moveTo({ row: head.row, col: 0 }, e.shiftKey);
      return;
    case 'End':
      handled();
      moveTo({ row: head.row, col: flowColumns(doc).length - 1 }, e.shiftKey);
      return;
    case 'PageDown':
    case 'PageUp': {
      handled();
      const rows = Math.max(1, Math.floor(scrollEl.clientHeight / settings.get('flowRowHeight')) - 1);
      moveTo({ row: head.row + (key === 'PageDown' ? rows : -rows), col: head.col }, e.shiftKey);
      return;
    }
    case 'Enter':
    case 'F2':
      handled();
      beginEdit(null);
      return;
    case 'Backspace':
    case 'Delete': {
      handled();
      // On one indented cell, Backspace takes the indent off first.
      const here = getCell(sheet, head.row, head.col);
      if (key === 'Backspace' && anchor.row === head.row && anchor.col === head.col && here?.indent) {
        change(() => shiftIndent(sheet, selRange(), -1));
        return;
      }
      change(() => clearRange(sheet, selRange()));
      return;
    }
    case 'Escape':
      handled();
      if (drawMode) {
        toggleDrawMode();
        return;
      }
      anchor = head;
      paintSelection();
      return;
  }
  if (!mod && !e.altKey && key.length === 1) {
    handled();
    beginEdit(key);
  }
}

// ── Mouse ───────────────────────────────────────────────────────────────────

function cellFromEvent(e: MouseEvent): CellPos | null {
  const t = (e.target as Element | null)?.closest?.('.pmd-flow-cell') as HTMLElement | null;
  if (!t) return null;
  return { row: Number(t.dataset['r']), col: Number(t.dataset['c']) };
}

function onGridMouseDown(e: MouseEvent): void {
  if (drawMode && e.button === 0) {
    e.preventDefault();
    drawClick(e);
    return;
  }
  const p = cellFromEvent(e);
  if (!p) return;
  if (editing && editing.row === p.row && editing.col === p.col) return;
  if (e.button === 2) {
    // Right-click inside the selection keeps it (for row ops on a range).
    const r = selRange();
    if (p.row >= r.r1 && p.row <= r.r2 && p.col >= r.c1 && p.col <= r.c2) return;
  }
  e.preventDefault();
  if (editing) commitEdit();
  gridEl.focus({ preventScroll: true });
  if (e.shiftKey) head = p;
  else anchor = head = p;
  paintSelection();
  if (e.button !== 0) return;
  const move = (ev: MouseEvent): void => {
    const q = cellFromEvent(ev);
    if (!q || (q.row === head.row && q.col === head.col)) return;
    head = q;
    paintSelection();
  };
  const up = (): void => {
    gridEl.removeEventListener('mousemove', move);
    window.removeEventListener('mouseup', up);
  };
  gridEl.addEventListener('mousemove', move);
  window.addEventListener('mouseup', up);
}

function onGridDblClick(e: MouseEvent): void {
  const p = cellFromEvent(e);
  if (!p) return;
  anchor = head = p;
  beginEdit(null);
}

interface MenuItem {
  label: string;
  run: () => void;
  disabled?: boolean;
  danger?: boolean;
}

let menuEl: HTMLElement | null = null;

function closeMenu(): void {
  menuEl?.remove();
  menuEl = null;
  window.removeEventListener('mousedown', onMenuOutside, true);
  window.removeEventListener('keydown', onMenuKey, true);
}

function onMenuOutside(e: MouseEvent): void {
  if (menuEl && !menuEl.contains(e.target as Node)) closeMenu();
}

function onMenuKey(e: KeyboardEvent): void {
  if (e.key === 'Escape') {
    e.preventDefault();
    e.stopPropagation();
    closeMenu();
  }
}

function showMenu(x: number, y: number, items: MenuItem[]): void {
  closeMenu();
  const m = el('div', 'pmd-flow-menu');
  m.setAttribute('role', 'menu');
  for (const it of items) {
    const b = el('button', `pmd-flow-menu-item${it.danger ? ' is-danger' : ''}`, it.label);
    b.type = 'button';
    b.setAttribute('role', 'menuitem');
    b.disabled = !!it.disabled;
    b.addEventListener('mousedown', (e) => e.preventDefault());
    b.addEventListener('click', () => {
      closeMenu();
      it.run();
    });
    m.appendChild(b);
  }
  document.body.appendChild(m);
  const r = m.getBoundingClientRect();
  m.style.left = `${Math.min(x, window.innerWidth - r.width - 4)}px`;
  m.style.top = `${Math.min(y, window.innerHeight - r.height - 4)}px`;
  menuEl = m;
  window.addEventListener('mousedown', onMenuOutside, true);
  window.addEventListener('keydown', onMenuKey, true);
}

/** Go to the card in the document that this cell was sent from. */
function jumpFrom(pos: CellPos): void {
  const src = doc ? getCell(activeSheet(doc), pos.row, pos.col)?.src : undefined;
  if (!src || !deps) return;
  void deps.jump(src).then((res) => {
    if (res.ok) return;
    if (res.error === 'doc-not-open') showToast(`Open ${res.docTitle ?? 'the document it came from'} to jump to this card.`);
    else showToast('That card isn’t in the document anymore.');
  });
}

function onGridContextMenu(e: MouseEvent): void {
  const p = cellFromEvent(e);
  if (!p || !doc) return;
  e.preventDefault();
  if (!getCell(activeSheet(doc), p.row, p.col)?.src) return;
  const mod = /Mac|iPhone|iPad/.test(navigator.platform) ? '⌘' : 'Ctrl+';
  showMenu(e.clientX, e.clientY, [{ label: `Jump to the card (${mod}J)`, run: () => jumpFrom(p) }]);
}

// ── Co-flowing ──────────────────────────────────────────────────────────────
// The flow shared over the relay. One window talks to the relay (whoever holds
// a Web Lock; if it closes, another takes over); the others get the changes
// the way they get any change made in another window.

let coflow: { code: string; host: boolean } | null = null;
let session: FlowSession | null = null;
let sessionStatus: FlowSessionStatus | null = null;
let peers: FlowPeer[] = [];
/** The code this window is set to follow (and wait on the lock for). */
let coflowWanted: string | null = null;
let coflowAbort: AbortController | null = null;
let releaseLock: (() => void) | null = null;
const COFLOW_LOCK = 'pmd-flow-coflow';

/** Hold the lock for the shared flow, then run `run` (a window that didn't
 *  start the session joins it from the room). Queues behind whoever has it. */
function holdCoflowLock(code: string, run: () => void | Promise<void>): void {
  const ctl = new AbortController();
  coflowAbort = ctl;
  const body = (lock: unknown): Promise<void> =>
    new Promise<void>((release) => {
      if (!lock || coflowWanted !== code) return release();
      releaseLock = release;
      void Promise.resolve(run()).catch(() => {});
    });
  if (!navigator.locks) {
    void body({});
    return;
  }
  navigator.locks.request(COFLOW_LOCK, { signal: ctl.signal }, body).catch(() => {});
}

/** Stop following the shared flow in this window. */
function dropLocalSession(): void {
  coflowAbort?.abort();
  coflowAbort = null;
  releaseLock?.();
  releaseLock = null;
  session?.stop();
  session = null;
  sessionStatus = null;
  peers = [];
  coflowWanted = null;
  paintPeers();
  updateShareButton();
}

/** The flow's shared state changed (here, or in another window): follow it. */
function syncCoflow(): void {
  const code = coflow?.code ?? null;
  if (code === coflowWanted) {
    updateShareButton();
    return;
  }
  dropLocalSession();
  coflowWanted = code;
  updateShareButton();
  if (code) holdCoflowLock(code, () => void followRoom(code));
}

/** This window stops sharing the flow (others follow through the state). */
function leaveSharing(): void {
  if (!coflow && !session) return;
  coflow = null;
  dropLocalSession();
  share({ op: 'none' });
}

function sessionDeps() {
  return {
    getDoc: () => doc!,
    onRemote: applyRemote,
    onStatus: (status: FlowSessionStatus) => {
      sessionStatus = status;
      updateShareButton();
      if (status === 'ended') {
        showToast('The shared flow was ended. Your copy stays here.');
        leaveSharing();
      } else if (status === 'full') {
        showToast('That shared flow is full (10 people at most).');
        leaveSharing();
      } else if (status === 'auth') {
        showToast('The relay refused this computer. Check Settings → Collaboration.');
      }
    },
    onPeers: (list: FlowPeer[]) => {
      peers = list;
      paintPeers();
      updateShareButton();
    },
  };
}

/** Join the room for `code` here, and keep trying if the relay can't be
 *  reached (a relaunch, or this window taking over from one that closed). */
async function followRoom(code: string): Promise<void> {
  const decoded = decodeFlowCode(code);
  while (decoded && coflowWanted === code && !session) {
    try {
      await ensureBakedRelay();
      const client = relayClient();
      if (!client) throw new RoomsError(0, 'no relay');
      const joined = await FlowSession.join({ client, ...decoded, ...sessionDeps() });
      if (coflowWanted !== code || !doc || preset) {
        joined.session.stop();
        return;
      }
      session = joined.session;
      // The room has the shared flow: this window shows that.
      doc = keepLocalSheet(joined.doc);
      share({ op: 'none' });
      clampSelection();
      render();
      updateShareButton();
      return;
    } catch (err) {
      if (err instanceof RoomsError && (err.status === 410 || err.status === 404)) {
        showToast('The shared flow was ended. Your copy stays here.');
        leaveSharing();
        return;
      }
      sessionStatus = 'offline';
      updateShareButton();
      await new Promise((r) => setTimeout(r, 5000));
    }
  }
}

/** Other people changed the flow: show it, without losing this window's
 *  place or what is being typed. */
function applyRemote(next: FlowDoc): void {
  if (preset) return;
  const was = doc?.columns;
  doc = keepLocalSheet(next);
  followPfOrder(was);
  // A flow with a file keeps that file current.
  if (fileHandle) {
    dirty = true;
    scheduleAutosave();
  }
  updateHeader();
  share({ op: 'none' });
  clampSelection();
  render();
}

function paintPeers(): void {
  for (const e of gridEl.querySelectorAll<HTMLElement>('.pmd-flow-peer')) {
    e.classList.remove('pmd-flow-peer');
    e.style.removeProperty('--pmd-flow-peer');
  }
  if (!doc) return;
  for (const p of peers) {
    if (p.sheetId !== doc.activeSheet) continue;
    const cell = cellEl(p.row, p.col);
    if (!cell) continue;
    cell.classList.add('pmd-flow-peer');
    cell.style.setProperty('--pmd-flow-peer', p.color);
  }
}

function updateShareButton(): void {
  shareBtn.setAttribute('aria-pressed', coflow ? 'true' : 'false');
  const live = !coflow || sessionStatus === null || sessionStatus === 'live';
  shareBtn.dataset['autosaveEffective'] = live ? 'true' : 'false';
  shareBtn.title = !coflow
    ? 'Share this flow'
    : live
      ? `Shared${peers.length ? `: ${peers.length + 1} here` : ''}`
      : 'Shared: offline, changes will go when it is back';
}

async function startSharing(): Promise<void> {
  if (!doc || preset) return;
  if (!collabEnabled()) {
    showToast('Turn on Enable collaboration in Settings → Collaboration first.');
    return;
  }
  await ensureBakedRelay();
  const client = relayClient();
  if (!client) {
    showToast('Set up a relay in Settings → Collaboration first.');
    return;
  }
  const ok = await confirmDialog(
    'Share this flow? Anyone you give the code to can edit it with you. It is encrypted, so the relay can’t read it.',
    { title: 'Share flow', okLabel: 'Share' },
  );
  if (!ok || !doc) return;
  if (editing) commitEdit();
  let started: FlowSession;
  try {
    started = await FlowSession.host({ client, ...sessionDeps() });
  } catch (err) {
    showToast(`The flow couldn’t be shared${err instanceof Error ? `: ${err.message}` : '.'}`);
    return;
  }
  session = started;
  coflow = { code: started.code, host: true };
  coflowWanted = started.code;
  holdCoflowLock(started.code, () => {});
  share({ op: 'none' });
  updateShareButton();
  started.localChanged();
  void navigator.clipboard.writeText(started.code).then(
    () => showToast('Sharing. The code is copied: send it to the people flowing with you.'),
    () => showToast('Sharing. Use the button again to copy the code.'),
  );
}

/** The Share button: start sharing, or open what you can do while shared. */
function onShareClick(): void {
  if (!coflow) {
    void startSharing();
    return;
  }
  const r = shareBtn.getBoundingClientRect();
  const status =
    sessionStatus === 'offline' || sessionStatus === 'auth'
      ? 'Offline: changes will go when it is back'
      : peers.length
        ? `Shared with ${peers.length} other${peers.length === 1 ? '' : 's'}`
        : 'Shared';
  showMenu(r.left, r.bottom + 4, [
    { label: status, run: () => {}, disabled: true },
    { label: 'Copy the share code', run: () => void navigator.clipboard.writeText(coflow!.code).then(() => showToast('The share code is copied.')) },
    coflow.host
      ? { label: 'Stop sharing for everyone', run: () => void stopSharing(true), danger: true }
      : { label: 'Leave the shared flow', run: () => void stopSharing(false), danger: true },
  ]);
}

async function stopSharing(forEveryone: boolean): Promise<void> {
  const current = coflow;
  if (!current) return;
  if (forEveryone) {
    const ok = await confirmDialog('Stop sharing for everyone? Nobody can join again, and your copy stays here.', {
      title: 'Share flow',
      okLabel: 'Stop sharing',
    });
    if (!ok) return;
    try {
      const decoded = decodeFlowCode(current.code);
      if (session) await session.close();
      else if (decoded) await relayClient()?.deleteRoom(decoded.roomId);
    } catch {
      showToast('The relay couldn’t be reached, so the shared flow is still open for others.');
    }
  }
  leaveSharing();
}

/** Join someone's shared flow by its code: the one given (the Receive pill's
 *  Join or rejoin a session box), or one asked for (the Join a Shared Flow
 *  command in Search Everything). */
export async function joinSharedFlow(code?: string): Promise<void> {
  if (!deps) {
    showToast('This screen is too small for the flow. Join it on a computer.');
    return;
  }
  if (presetBusy()) return;
  if (!collabEnabled()) {
    showToast('Turn on Enable collaboration in Settings → Collaboration first.');
    return;
  }
  const typed =
    code ??
    (await promptForText({
      message: 'Join a shared flow',
      detail: 'Paste the share code they sent you.',
      okLabel: 'Join',
    }));
  if (!typed) return;
  const decoded = decodeFlowCode(typed);
  if (!decoded) {
    showToast('That isn’t a flow share code.');
    return;
  }
  await ensureBakedRelay();
  const client = relayClient();
  if (!client) {
    showToast('Set up a relay in Settings → Collaboration first.');
    return;
  }
  if (!(await settleUnsaved())) return;
  let joined: { session: FlowSession; doc: FlowDoc };
  try {
    joined = await FlowSession.join({ client, ...decoded, ...sessionDeps() });
  } catch (err) {
    showToast(err instanceof RoomsError && (err.status === 410 || err.status === 404) ? 'That shared flow has ended.' : 'The shared flow couldn’t be reached.');
    return;
  }
  adopt(joined.doc, null, null);
  session = joined.session;
  coflow = { code: joined.session.code, host: false };
  coflowWanted = coflow.code;
  holdCoflowLock(coflow.code, () => {});
  share({ op: 'none' });
  updateShareButton();
}

// ── Find ────────────────────────────────────────────────────────────────────

function findInThisFlow(): void {
  if (!doc) return;
  openFlowFind({
    getDoc: () => doc,
    cellEl,
    goTo: (m) => {
      if (editing) commitEdit();
      selectSheet(m.sheetId);
      anchor = head = { row: m.row, col: m.col };
      paintSelection();
      scrollCellIntoView(head);
    },
    done: () => gridEl.focus({ preventScroll: true }),
  });
}

// ── Speech doc ──────────────────────────────────────────────────────────────

function setSpeech(on: boolean): void {
  if (preset || (on && !doc)) return;
  isSpeech = on;
  if (on && deps?.getSpeechUid()) deps.clearDocSpeech();
  updateHeader();
  persistSoon();
}

/** Called before the ribbon's send-to-speech commands. True = the flow is
 *  the speech doc and took the send. */
export function flowHandlesSpeechSend(atEnd: boolean): boolean {
  if (!doc || !isSpeech || !deps) return false;
  if (focused) {
    showToast('Put the cursor in a document to send its card to the flow.');
    return true;
  }
  const res = deps.extract();
  if (!res.ok) {
    showToast(
      res.error === 'no-active-doc'
        ? 'No document is open to send from.'
        : 'Nothing to send: put the cursor in a card or heading, or select some text.',
    );
    return true;
  }
  const runs = planFlowSend(res.items, { sectionTitles: settings.get('flowSendSectionTitles') });
  if (runs.length === 0) {
    showToast('Nothing to send there.');
    return true;
  }
  if (editing) commitEdit();
  let total = 0;
  let lastSheet: FlowSheet | null = null;
  let lastPos: CellPos = head;
  change(() => {
    for (const run of runs) {
      let sheet = activeSheet(doc!);
      if (run.pocket) {
        const name = run.pocket.trim();
        const found = doc!.sheets.find((s) => s.name.trim().toLowerCase() === name.toLowerCase());
        if (found) sheet = found;
        else {
          sheet = makeSheet(uniqueSheetName(doc!, name));
          doc!.sheets.push(sheet);
        }
      }
      if (run.rows.length === 0) {
        lastSheet = sheet;
        continue;
      }
      const col = head.col;
      const used = lastUsedRow(sheet, col);
      const from = atEnd || sheet.id !== doc!.activeSheet ? (used < 0 ? 0 : used + 2) : head.row;
      const start = findFreeRun(sheet, col, from, run.rows.length);
      run.rows.forEach((cell, i) => {
        if (cell) setCell(sheet, start + i, col, cell);
      });
      if (start + run.rows.length + 2 > sheet.rows) sheet.rows = Math.min(MAX_ROWS, start + run.rows.length + 20);
      total += run.rows.filter(Boolean).length;
      lastSheet = sheet;
      lastPos = { row: start + run.rows.length, col };
    }
    if (lastSheet) doc!.activeSheet = (lastSheet as FlowSheet).id;
    anchor = head = lastPos;
  });
  const where = lastSheet ? (lastSheet as FlowSheet).name : activeSheet(doc).name;
  showToast(total === 0 ? `Opened ${where} in the flow.` : `Sent ${total} row${total === 1 ? '' : 's'} to ${where}${mode === 'min' || mode === 'hidden' ? ' (the flow is minimized)' : ''}.`);
  scrollCellIntoView(head);
  return true;
}

/** The ribbon's "Mark active doc as speech doc", while the flow has focus,
 *  marks the flow. True = handled. */
export function flowHandlesMarkSpeech(): boolean {
  if (!focused || !doc) return false;
  setSpeech(!isSpeech);
  return true;
}

export function flowIsFocused(): boolean {
  return focused;
}

// ── Install ─────────────────────────────────────────────────────────────────

export function installFlowDock(d: FlowDockDeps): void {
  if (deps) return;
  deps = d;
  buildDom();
  buildFormatPanel();
  gridEl.addEventListener('mousemove', (e) => {
    if (!drawMode || !drawStart) return;
    const p = contentPoint(e);
    drawCursor = { x: p.x, y: p.y };
    drawArrows();
  });
  if (typeof BroadcastChannel !== 'undefined') {
    channel = new BroadcastChannel(SYNC_CHANNEL);
    channel.addEventListener('message', onSyncMessage);
  }
  restoreState();
  applyAppearance();
  if (doc) render();
  applyLayout();
  updateHeader();
  document.addEventListener('focusin', onDocFocusIn);
  document.addEventListener('mousedown', onDocMouseDown, true);
  // A flow (.xlsx) opened from Finder / Explorer ("Open with CardMirror").
  const electronHost = getElectronHost();
  if (electronHost) {
    electronHost.onOpenFlow((p) => void openFlowFromPath(p.path));
    void electronHost.takePendingFlow().then((p) => {
      if (p) void openFlowFromPath(p);
    });
  }
  document.getElementById('ribbon')?.addEventListener('click', onRibbonClick, true);
  settings.subscribe(() => {
    applyAppearance();
    if (doc) render();
  });
  // The theme sets its colors on the root element (light / dark, theme colors,
  // the system changing): the lines follow.
  new MutationObserver(applyLineColors).observe(document.documentElement, {
    attributes: true,
    attributeFilter: ['data-theme', 'style'],
  });
  d.onSpeechChange(() => {
    // A document marked as speech doc takes the role from the flow.
    if (isSpeech && d.getSpeechUid()) {
      isSpeech = false;
      updateHeader();
      persistSoon();
    }
  });
  window.addEventListener('resize', () => {
    if (mode === 'max' || mode === 'open') {
      const want = mode === 'max' ? maxOpenPx() : Math.min(Math.max(openHeight, MIN_OPEN_PX), maxOpenPx() - 40);
      const cur = parseFloat(getComputedStyle(document.documentElement).getPropertyValue('--pmd-flow-dock-h'));
      if (Math.abs(cur - want) > 1) document.documentElement.style.setProperty('--pmd-flow-dock-h', `${Math.round(want)}px`);
    }
  });
  window.addEventListener('beforeunload', () => {
    // What is being typed in a cell counts too.
    if (editing) commitEdit();
    if (saveTimer !== null) {
      window.clearTimeout(saveTimer);
      persistNow();
    }
    // The file claim goes with this window; another window that saves next
    // claims it again.
    if (claimer === WINDOW_TOKEN) {
      claimer = null;
      share({ op: 'none' });
      persistNow();
    }
  });

  const newBtn = document.getElementById('flow-toggle-btn');
  newBtn?.addEventListener('mousedown', (e) => e.preventDefault());
  newBtn?.addEventListener('click', () => void newFlow());
}

/** Test hook: the current flow and selection. */
export function _flowStateForTests(): { doc: FlowDoc | null; head: CellPos; mode: DockMode; isSpeech: boolean } {
  return { doc: doc ? cloneDoc(doc) : null, head, mode, isSpeech };
}
