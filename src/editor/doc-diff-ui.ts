/**
 * "Compare documents" — home-screen entry point for doc-diff.ts.
 *
 * Two steps in one overlay (content swaps in place, same convention as
 * `web-file-tools.ts`'s progress modal): pick two files, then see a
 * side-by-side diff of their text — added/removed lines colored the way
 * a code diff (GitHub, `git diff --color`) shows them. Neither file
 * becomes the live doc; both are parsed straight from their bytes and
 * thrown away when the dialog closes.
 *
 * Fullscreen, not a bounded popup (field request, 2026-09-18) — the
 * dialog fills the viewport, with a fixed topbar and independently
 * scrolling panes below it. The results step gets an outline rail on
 * each side, built from `collectHeadings` — the SAME doc-only heading
 * walk the real nav panel (`nav-panel.ts`) uses — so clicking a heading
 * scrolls the diff table to the matching line, without needing a live
 * EditorView (there isn't one here; both docs are parsed, never mounted).
 */

import type { Node as PMNode } from 'prosemirror-model';
import { getElectronHost, getHost } from './host/index.js';
import type { FileFilter } from './host/types.js';
import { alertDialog } from './text-prompt.js';
import { showToast } from './toast.js';
import { installModalKeys, captureFocusForDialog, armDialogFocus } from './text-prompt.js';
import { pushOverlay, popOverlay } from './overlay-stack.js';
import { parseNative } from '../native/index.js';
import { fromDocxFull } from '../import/index.js';
import { EditorState } from 'prosemirror-state';
import { EditorView } from 'prosemirror-view';
import { NavigationPanel } from './nav-panel.js';
import {
  extractDiffLines,
  diffLines,
  toDiffRows,
  summarize,
  wordDiff,
  cellMark,
  outlineDiffStatuses,
  type DiffRow,
  type LineMark,
} from './doc-diff.js';
import { planMerge, buildMerged, type MergePlan, type MergeChoice } from './doc-merge.js';
import { serializeNative } from '../native/index.js';
import { toDocx } from '../export/index.js';
import { settings } from './settings.js';
import { READING_LINE_FRACTION, readingLineOffset } from './reading-line.js';
import { enterTakeover } from './window-takeover.js';

// The same shape the main Open dialog uses (an "either kind" group first, then
// one group per kind): a lone filter group left the macOS picker unable to
// select anything for one user.
const DOC_FILTERS: FileFilter[] = [
  { name: 'CardMirror or Word documents', extensions: ['cmir', 'docx'] },
  { name: 'CardMirror native (.cmir)', extensions: ['cmir'] },
  { name: 'Microsoft Word (.docx)', extensions: ['docx'] },
];

/** A `.docx` is a zip and starts `PK`; native `.cmir` never does —
 *  the same sniff `index.ts`'s own open path uses, kept local here so
 *  this feature doesn't import from that large, side-effecting module. */
function bytesLookLikeDocx(bytes: Uint8Array): boolean {
  return bytes.length >= 2 && bytes[0] === 0x50 && bytes[1] === 0x4b;
}

async function parseDiffDoc(bytes: Uint8Array): Promise<PMNode> {
  if (bytesLookLikeDocx(bytes)) return (await fromDocxFull(bytes)).doc;
  return parseNative(bytes).doc;
}

interface PickedFile {
  name: string;
  /** Where the file lives on disk (desktop only; absent for the web edition or a
   *  document that has no file). Shown so two files with the same name can be
   *  told apart. */
  path?: string;
  /** The file's bytes, parsed when Compare runs. */
  bytes?: Uint8Array;
  /** A document that is already parsed (a window's live content), used instead of `bytes`. */
  doc?: PMNode;
}

/** One side handed to `openDocDiff` ready-made, so the dialog skips its file pickers. */
export type DiffSide = PickedFile;

/** The folder part of a path, without the trailing separator ("" when there is none). */
export function folderOfPath(p: string): string {
  const i = Math.max(p.lastIndexOf('/'), p.lastIndexOf('\\'));
  return i > 0 ? p.slice(0, i) : '';
}

/** A one-line path that keeps its END when it does not fit (the part that tells
 *  files apart), cutting from the left with an ellipsis. The full path is the tooltip. */
function pathEl(p: string, className = 'pmd-doc-diff-path'): HTMLElement {
  const el = document.createElement('span');
  el.className = className;
  el.title = p;
  const inner = document.createElement('bdi');
  inner.textContent = p;
  el.appendChild(inner);
  return el;
}

function unsavedEl(): HTMLElement {
  const el = document.createElement('span');
  el.className = 'pmd-doc-diff-path pmd-doc-diff-path-none';
  el.textContent = 'Not saved to a file';
  return el;
}

async function docOf(side: PickedFile): Promise<PMNode> {
  if (side.doc) return side.doc;
  if (!side.bytes) throw new Error(`${side.name} has no content`);
  return parseDiffDoc(side.bytes);
}

class DocDiffModal {
  private readonly overlay: HTMLDivElement;
  private readonly dialog: HTMLDivElement;
  private readonly overlayToken = pushOverlay();
  private readonly restoreFocus: () => void;
  private readonly removeKeys: () => void;
  private a: PickedFile | null = null;
  private b: PickedFile | null = null;
  /** The parsed pair behind the current results, kept for "Merge into new file". */
  private parsed: { docA: PMNode; docB: PMNode } | null = null;
  private closed = false;
  /** The user picked the files here (not the disk-conflict dialogs, which
   *  hand both in). Only then does the desktop app compare in a window of
   *  its own. */
  private picked = false;
  /** Names the window "Compare documents" and keeps documents from opening
   *  into it while this is open. */
  private readonly releaseTakeover: () => void;
  /** Settles when the dialog closes. */
  readonly done: Promise<void>;
  private resolveDone: () => void = () => {};
  /** Hidden read-only views behind each side's real navigation panel. */
  private navViews: EditorView[] = [];
  /** Rows keyed by their (trimmed) text, one array per occurrence — a
   *  heading title (e.g. a short tag) can repeat, so the Nth outline
   *  entry with that text jumps to the Nth row with that text, not
   *  always the first. Rebuilt on every `renderResults`. */
  private leftRowsByText = new Map<string, HTMLElement[]>();
  private rightRowsByText = new Map<string, HTMLElement[]>();
  /** Same keying as the row maps: each line's diff mark, per occurrence, so
   *  the outline can colour its entries green / red / yellow. */
  private leftMarksByText = new Map<string, LineMark[]>();
  private rightMarksByText = new Map<string, LineMark[]>();
  /** Each side's textblock positions by (trimmed) text, in document order —
   *  the Nth row with some text is the Nth textblock with it. */
  private posIndex: { left: Map<string, number[]>; right: Map<string, number[]> } = {
    left: new Map(),
    right: new Map(),
  };
  /** Per table row: the document position of each side's line (null for a
   *  blank cell or a line with no text). Drives the outlines' "you are here"
   *  highlight and pairs matching headings so the two outlines fold together. */
  private rowAnchors: Array<{ left: number | null; right: number | null }> = [];
  private readonly navs: { left: NavigationPanel | null; right: NavigationPanel | null } = {
    left: null,
    right: null,
  };
  /** Heading position on one side → the matching heading's position on the other. */
  private pairLeftToRight = new Map<number, number>();
  private pairRightToLeft = new Map<number, number>();
  private removeTableFollow: (() => void) | null = null;
  private followPausedUntil = 0;

  constructor(preload: { a?: PickedFile; b?: PickedFile } = {}) {
    this.done = new Promise<void>((resolve) => {
      this.resolveDone = resolve;
    });
    this.a = preload.a ?? null;
    this.b = preload.b ?? null;
    this.picked = !(this.a && this.b);
    this.overlay = document.createElement('div');
    this.overlay.className = 'pmd-doc-diff-overlay';
    this.dialog = document.createElement('div');
    this.dialog.className = 'pmd-doc-diff-dialog';
    this.overlay.appendChild(this.dialog);

    this.overlay.addEventListener('click', (e) => {
      if (e.target === this.overlay) this.close();
    });
    this.releaseTakeover = enterTakeover('Compare documents');
    this.restoreFocus = captureFocusForDialog();
    this.removeKeys = installModalKeys(this.dialog, this.overlayToken, (e) => {
      if (e.key === 'Escape') {
        this.close();
        return true;
      }
      return false;
    });

    // Both sides handed in (the disk-conflict dialogs): go straight to the diff.
    const preloaded = !!(this.a && this.b);
    if (!preloaded) this.renderPicker();
    document.body.appendChild(this.overlay);
    if (preloaded) void this.runCompare();
  }

  private close(): void {
    if (this.closed) return;
    this.closed = true;
    this.destroyNavViews();
    this.removeKeys();
    this.releaseTakeover();
    popOverlay(this.overlayToken);
    this.overlay.remove();
    this.restoreFocus();
    this.resolveDone();
  }

  /** Choose the file for one row. The picker lets you select several at once:
   *  two files fill both rows (in the order the picker returns them), one file
   *  fills the row you clicked, and a third or later one is left out. */
  private async pick(side: 'a' | 'b'): Promise<void> {
    const host = getHost();
    let opened: Array<{ name: string; bytes: Uint8Array; handle?: unknown }>;
    try {
      if (host.openFiles) {
        opened = await host.openFiles({ filters: DOC_FILTERS });
      } else {
        const one = await host.openFile({ filters: DOC_FILTERS });
        opened = one ? [one] : [];
      }
    } catch (err) {
      void alertDialog(`Couldn't open the file: ${err instanceof Error ? err.message : err}`);
      return;
    }
    if (opened.length === 0) return;
    const toPicked = (f: { name: string; bytes: Uint8Array; handle?: unknown }): PickedFile => ({
      name: f.name,
      bytes: f.bytes,
      ...(typeof f.handle === 'string' && f.handle ? { path: f.handle } : {}),
    });
    if (opened.length === 1) {
      if (side === 'a') this.a = toPicked(opened[0]!);
      else this.b = toPicked(opened[0]!);
    } else {
      this.a = toPicked(opened[0]!);
      this.b = toPicked(opened[1]!);
      if (opened.length > 2) {
        showToast(`You picked ${opened.length} files; comparing the first two.`);
      }
    }
    this.renderPicker();
  }

  private topbar(infoEl: HTMLElement, actions: HTMLElement[]): HTMLElement {
    const bar = document.createElement('div');
    bar.className = 'pmd-doc-diff-topbar';
    const info = document.createElement('div');
    info.className = 'pmd-doc-diff-topbar-info';
    info.appendChild(infoEl);
    bar.appendChild(info);
    const actionsEl = document.createElement('div');
    actionsEl.className = 'pmd-doc-diff-topbar-actions';
    actionsEl.append(...actions);
    bar.appendChild(actionsEl);
    return bar;
  }

  private button(label: string, primary: boolean, onClick: () => void): HTMLButtonElement {
    const btn = document.createElement('button');
    btn.type = 'button';
    btn.className = primary ? 'pmd-doc-diff-btn pmd-doc-diff-btn-primary' : 'pmd-doc-diff-btn';
    btn.textContent = label;
    btn.addEventListener('click', onClick);
    return btn;
  }

  private renderPicker(): void {
    this.destroyNavViews();
    this.dialog.replaceChildren();
    armDialogFocus(this.dialog, 'dialog', 'Compare documents');

    const titleWrap = document.createElement('div');
    const heading = document.createElement('h2');
    heading.className = 'pmd-doc-diff-heading';
    heading.textContent = 'Compare documents';
    titleWrap.appendChild(heading);
    const cancel = this.button('Cancel', false, () => this.close());
    const compare = this.button('Compare', true, () => void this.runCompare());
    compare.disabled = !this.a || !this.b;
    this.dialog.appendChild(this.topbar(titleWrap, [cancel, compare]));

    const body = document.createElement('div');
    body.className = 'pmd-doc-diff-picker-body';
    const blurb = document.createElement('p');
    blurb.className = 'pmd-doc-diff-blurb';
    blurb.textContent = 'Choose two .cmir or .docx files to see a line-by-line diff of their text, or merge them into one new file. You can select both in one go.';
    body.appendChild(blurb);

    const rows = document.createElement('div');
    rows.className = 'pmd-doc-diff-picker-rows';
    rows.appendChild(this.pickerRow('First document', this.a, () => void this.pick('a')));
    rows.appendChild(this.pickerRow('Second document', this.b, () => void this.pick('b')));
    body.appendChild(rows);
    this.dialog.appendChild(body);
  }

  private pickerRow(label: string, picked: PickedFile | null, onPick: () => void): HTMLElement {
    const row = document.createElement('div');
    row.className = 'pmd-doc-diff-picker-row';
    const labelEl = document.createElement('span');
    labelEl.className = 'pmd-doc-diff-picker-label';
    labelEl.textContent = label;
    const main = document.createElement('div');
    main.className = 'pmd-doc-diff-picker-main';
    const nameEl = document.createElement('span');
    nameEl.className = 'pmd-doc-diff-picker-name';
    nameEl.textContent = picked ? picked.name : 'No file chosen';
    if (!picked) nameEl.classList.add('pmd-doc-diff-picker-name-empty');
    main.appendChild(nameEl);
    // Where it lives: the folder, so two files with one name can be told apart.
    const folder = picked?.path ? folderOfPath(picked.path) : '';
    if (picked?.path && folder) main.appendChild(pathEl(folder));
    const btn = this.button(picked ? 'Change…' : 'Choose…', false, onPick);
    row.append(labelEl, main, btn);
    return row;
  }

  private async runCompare(): Promise<void> {
    if (!this.a || !this.b) return;
    const { a, b } = this;
    if (this.picked && this.openCompareWindow(a, b)) return;
    this.renderWorking();
    let docA: PMNode;
    let docB: PMNode;
    try {
      [docA, docB] = await Promise.all([docOf(a), docOf(b)]);
    } catch (err) {
      this.renderPicker();
      void alertDialog(`Couldn't read one of the documents: ${err instanceof Error ? err.message : err}`);
      return;
    }
    // Let the "Working…" label paint before a big diff holds the thread.
    await new Promise<void>((resolve) => window.setTimeout(resolve, 0));
    let lines;
    try {
      lines = diffLines(extractDiffLines(docA), extractDiffLines(docB));
    } catch (err) {
      this.renderPicker();
      void alertDialog(`Couldn't compare these documents: ${err instanceof Error ? err.message : err}`);
      return;
    }
    this.parsed = { docA, docB };
    this.renderResults(a.name, b.name, docA, docB, lines);
  }

  /** Desktop, two files on disk: compare them in the Downfile window's
   *  layout (fork, 2026-12-17): the first file read-only on the left, an
   *  unsaved copy of the second on the right where the merges go, outlines
   *  that fold together, and no ribbon or status bar. Neither file changes;
   *  Save as keeps the merged copy. False when that isn't possible (the web
   *  edition, a side with no file), so the comparison shows here instead. */
  private openCompareWindow(a: PickedFile, b: PickedFile): boolean {
    const electron = getElectronHost();
    if (!electron || !a.path || !b.path || !b.bytes) return false;
    const format = /\.cmir$/i.test(b.name) ? 'cmir' : /\.docx$/i.test(b.name) ? 'docx' : null;
    if (!format) return false;
    const merged = b.name.replace(/(\.[^.]+)$/, ' (merged)$1');
    void getHost()
      .spawnWindow({
        filename: merged,
        bytes: b.bytes,
        handle: null,
        format,
        uid: null,
        downfile: { fromPath: a.path, fromName: a.name, compare: true },
      })
      .catch((err: unknown) => showToast(`Couldn't open the comparison: ${err instanceof Error ? err.message : String(err)}`));
    this.close();
    return true;
  }

  private renderMerge(): void {
    if (!this.a || !this.b || !this.parsed) return;
    const { a, b } = this;
    const { docA, docB } = this.parsed;
    let plan: MergePlan;
    try {
      plan = planMerge(docA, docB);
    } catch (err) {
      void alertDialog(`Couldn't merge these documents: ${err instanceof Error ? err.message : err}`);
      return;
    }
    this.destroyNavViews();
    this.dialog.replaceChildren();
    armDialogFocus(this.dialog, 'dialog', `Merging ${a.name} and ${b.name}`);

    const titleWrap = document.createElement('div');
    const heading = document.createElement('h2');
    heading.className = 'pmd-doc-diff-heading';
    heading.textContent = 'Merge into new file';
    const summary = document.createElement('div');
    summary.className = 'pmd-doc-diff-summary';
    summary.textContent =
      `${a.name} + ${b.name}: ${plan.onlyA} line${plan.onlyA === 1 ? '' : 's'} only in the first and ` +
      `${plan.onlyB} only in the second are kept; ${plan.conflicts} conflict${plan.conflicts === 1 ? '' : 's'}.`;
    titleWrap.append(heading, summary);
    const back = this.button('Back', false, () => void this.runCompare());
    const format = document.createElement('select');
    format.className = 'pmd-doc-merge-format';
    format.setAttribute('aria-label', 'File format');
    for (const [value, label] of [
      ['docx', 'Word (.docx)'],
      ['cmir', 'CardMirror (.cmir)'],
    ] as const) {
      const opt = document.createElement('option');
      opt.value = value;
      opt.textContent = label;
      format.appendChild(opt);
    }
    const save = this.button('Save merged file…', true, () => void this.saveMerged(plan, format.value === 'cmir'));
    this.dialog.appendChild(this.topbar(titleWrap, [back, format, save]));

    const body = document.createElement('div');
    body.className = 'pmd-doc-diff-picker-body pmd-doc-merge-body';
    const blurb = document.createElement('p');
    blurb.className = 'pmd-doc-diff-blurb';
    blurb.textContent =
      plan.conflicts === 0
        ? 'The two documents don\u2019t conflict anywhere. Saving combines them into a new file.'
        : 'These lines were edited differently in each document. Pick which version goes in the merged file; everything else is combined automatically.';
    body.appendChild(blurb);

    for (const item of plan.items) {
      if (item.kind !== 'conflict') continue;
      const box = document.createElement('div');
      box.className = 'pmd-doc-merge-conflict';
      const { left, right } = wordDiff(item.a.text, item.b.text);
      const side = (label: string, segs: typeof left, tag: 'del' | 'ins'): HTMLElement => {
        const el = document.createElement('div');
        el.className = 'pmd-doc-merge-version';
        const lab = document.createElement('span');
        lab.className = 'pmd-doc-merge-label';
        lab.textContent = label;
        const txt = document.createElement('span');
        for (const seg of segs) {
          if (!seg.changed) {
            txt.append(seg.text);
            continue;
          }
          const w = document.createElement(tag);
          w.className = 'pmd-doc-diff-word';
          w.textContent = seg.text;
          txt.appendChild(w);
        }
        el.append(lab, txt);
        return el;
      };
      box.append(side(a.name, left, 'del'), side(b.name, right, 'ins'));
      const choices = document.createElement('div');
      choices.className = 'pmd-doc-merge-choices';
      const options: Array<[MergeChoice, string]> = [
        ['a', 'Keep first'],
        ['b', 'Keep second'],
        ['both', 'Keep both'],
      ];
      for (const [value, text] of options) {
        const lab = document.createElement('label');
        const radio = document.createElement('input');
        radio.type = 'radio';
        radio.name = `merge-conflict-${plan.items.indexOf(item)}`;
        radio.checked = item.choice === value;
        radio.addEventListener('change', () => {
          item.choice = value;
        });
        lab.append(radio, document.createTextNode(` ${text}`));
        choices.appendChild(lab);
      }
      box.appendChild(choices);
      body.appendChild(box);
    }
    this.dialog.appendChild(body);
  }

  private async saveMerged(plan: MergePlan, asCmir: boolean): Promise<void> {
    if (!this.parsed) return;
    try {
      const merged = buildMerged(plan, this.parsed.docA);
      const bytes = asCmir ? serializeNative(merged) : await toDocx(merged, { defaultFont: settings.get('bodyFont') });
      const saved = await getHost().saveAs(asCmir ? 'Merged.cmir' : 'Merged.docx', bytes, {
        filters: asCmir
          ? [{ name: 'CardMirror document', extensions: ['cmir'] }]
          : [{ name: 'Word document', extensions: ['docx'] }],
      });
      if (saved) this.close();
    } catch (err) {
      void alertDialog(`Couldn't save the merged file: ${err instanceof Error ? err.message : err}`);
    }
  }

  private renderWorking(): void {
    this.dialog.replaceChildren();
    armDialogFocus(this.dialog, 'dialog', 'Compare documents');
    const label = document.createElement('div');
    label.className = 'pmd-doc-diff-working';
    label.setAttribute('role', 'status');
    label.textContent = 'Comparing…';
    this.dialog.appendChild(label);
  }

  private renderResults(
    nameA: string,
    nameB: string,
    docA: PMNode,
    docB: PMNode,
    lines: ReturnType<typeof diffLines>,
  ): void {
    this.dialog.replaceChildren();
    armDialogFocus(this.dialog, 'dialog', `Comparing ${nameA} and ${nameB}`);
    this.destroyNavViews();
    this.leftRowsByText = new Map();
    this.rightRowsByText = new Map();
    this.leftMarksByText = new Map();
    this.rightMarksByText = new Map();
    this.posIndex = { left: textblockPositions(docA), right: textblockPositions(docB) };
    this.rowAnchors = [];

    const info = document.createElement('div');
    const names = document.createElement('div');
    names.className = 'pmd-doc-diff-names';
    const nameAEl = document.createElement('span');
    nameAEl.className = 'pmd-doc-diff-name-remove';
    nameAEl.textContent = nameA;
    const vs = document.createElement('span');
    vs.className = 'pmd-doc-diff-vs';
    vs.textContent = '→';
    const nameBEl = document.createElement('span');
    nameBEl.className = 'pmd-doc-diff-name-add';
    nameBEl.textContent = nameB;
    names.append(nameAEl, vs, nameBEl);
    info.appendChild(names);
    // The full path of each file under its name (when the file has one): the
    // same colours as the names, so it is clear which path belongs to which side.
    const pathA = this.a?.path;
    const pathB = this.b?.path;
    if (pathA || pathB) {
      const paths = document.createElement('div');
      paths.className = 'pmd-doc-diff-paths';
      const line = (sign: string, cls: string, p: string | undefined): void => {
        const row = document.createElement('div');
        row.className = 'pmd-doc-diff-path-row';
        const mark = document.createElement('span');
        mark.className = `pmd-doc-diff-path-mark ${cls}`;
        mark.textContent = sign;
        row.append(mark, p ? pathEl(p) : unsavedEl());
        paths.appendChild(row);
      };
      line('\u2212', 'pmd-doc-diff-name-remove', pathA);
      line('+', 'pmd-doc-diff-name-add', pathB);
      info.appendChild(paths);
    }

    const { added, removed, unchanged } = summarize(lines);
    const summary = document.createElement('div');
    summary.className = 'pmd-doc-diff-summary';
    if (added === 0 && removed === 0) {
      summary.textContent = unchanged === 0 ? 'Both documents are empty.' : 'No differences.';
    } else {
      const addEl = document.createElement('span');
      addEl.className = 'pmd-doc-diff-summary-add';
      addEl.textContent = `+${added}`;
      const removeEl = document.createElement('span');
      removeEl.className = 'pmd-doc-diff-summary-remove';
      removeEl.textContent = `−${removed}`;
      summary.append(
        addEl,
        document.createTextNode(' '),
        removeEl,
        document.createTextNode(' line' + (added + removed === 1 ? '' : 's') + ' changed'),
      );
    }
    info.appendChild(summary);

    const back = this.button('Compare different files', false, () => this.renderPicker());
    const merge = this.button('Merge into new file…', false, () => this.renderMerge());
    const close = this.button('Close', true, () => this.close());
    this.dialog.appendChild(this.topbar(info, [back, merge, close]));

    const body = document.createElement('div');
    body.className = 'pmd-doc-diff-results-body';

    const table = document.createElement('div');
    table.className = 'pmd-doc-diff-table';
    table.setAttribute('role', 'table');
    if (added === 0 && removed === 0 && unchanged === 0) {
      const empty = document.createElement('p');
      empty.className = 'pmd-doc-diff-empty';
      empty.textContent = 'Neither document has any readable text.';
      table.appendChild(empty);
    } else {
      for (const row of toDiffRows(lines)) table.appendChild(this.buildRow(row));
    }

    // Pair up the headings that sit in the same row on both sides, so folding
    // one outline folds the other.
    this.pairLeftToRight = new Map();
    this.pairRightToLeft = new Map();
    for (const a of this.rowAnchors) {
      if (a.left !== null && a.right !== null) {
        this.pairLeftToRight.set(a.left, a.right);
        this.pairRightToLeft.set(a.right, a.left);
      }
    }

    body.appendChild(this.buildOutline(nameA, docA, 'left'));
    body.appendChild(table);
    body.appendChild(this.buildOutline(nameB, docB, 'right'));
    this.dialog.appendChild(body);
    this.installTableFollow(table);
  }

  private destroyNavViews(): void {
    this.removeTableFollow?.();
    this.removeTableFollow = null;
    this.navs.left = null;
    this.navs.right = null;
    for (const v of this.navViews) v.destroy();
    this.navViews = [];
  }

  /** The outlines show where you are in the comparison, the way the real outline
   *  does while you scroll a document: the heading at the reading line (a third
   *  of the way down the table) is lit on BOTH sides, and each outline scrolls
   *  to keep it in view. Rows with a blank side carry the nearest line above. */
  private installTableFollow(table: HTMLElement): void {
    let frame = 0;
    const update = (): void => {
      frame = 0;
      const rows = table.children;
      if (rows.length === 0 || this.rowAnchors.length === 0) return;
      const box = table.getBoundingClientRect();
      if (box.height === 0) return;
      // A jump from the outline has just put its entry on both sides; the scroll
      // it caused must not move the highlight off it.
      if (performance.now() < this.followPausedUntil) return;
      // Eases down from the top like the real outline's reading line, so the very
      // first rows light up while the document is still at its start.
      const line = box.top + readingLineOffset(box.height, table.scrollTop);
      // Last row whose top is at or above the reading line.
      let lo = 0;
      let hi = rows.length - 1;
      while (lo < hi) {
        const mid = (lo + hi + 1) >> 1;
        if (rows[mid]!.getBoundingClientRect().top <= line) lo = mid;
        else hi = mid - 1;
      }
      for (const side of ['left', 'right'] as const) {
        let pos: number | null = null;
        for (let i = Math.min(lo, this.rowAnchors.length - 1); i >= 0 && pos === null; i--) {
          pos = this.rowAnchors[i]![side];
        }
        // Before the first line on this side: nothing is lit yet.
        if (pos !== null) this.navs[side]?.setCaretHeading(pos, null, { fromScroll: true });
      }
    };
    const schedule = (): void => {
      if (frame === 0) frame = requestAnimationFrame(update);
    };
    table.addEventListener('scroll', schedule, { passive: true });
    window.addEventListener('resize', schedule);
    this.removeTableFollow = () => {
      table.removeEventListener('scroll', schedule);
      window.removeEventListener('resize', schedule);
      if (frame !== 0) cancelAnimationFrame(frame);
      frame = 0;
    };
    schedule();
  }

  /** One side's outline: the app's REAL navigation panel (level buttons,
   *  chevron / double-click collapse, search, per-type styling), run
   *  read-only against a hidden view of the parsed document. Clicking an
   *  entry makes the panel move that view's selection; we catch the
   *  selection and scroll the diff table to the matching row (matched by
   *  text, Nth occurrence, since the diff rows aren't tied to doc
   *  positions). */
  private buildOutline(name: string, doc: PMNode, side: 'left' | 'right'): HTMLElement {
    const rail = document.createElement('div');
    rail.className = `pmd-doc-diff-outline pmd-doc-diff-outline-${side}`;
    const title = document.createElement('div');
    title.className = 'pmd-doc-diff-outline-title';
    title.textContent = name;
    const outlinePath = side === 'left' ? this.a?.path : this.b?.path;
    if (outlinePath) title.title = outlinePath;
    rail.appendChild(title);
    const legend = document.createElement('div');
    legend.className = 'pmd-doc-diff-outline-legend';
    const key = (cls: string, label: string): HTMLElement => {
      const item = document.createElement('span');
      item.className = `pmd-doc-diff-outline-key pmd-doc-diff-outline-key-${cls}`;
      item.textContent = label;
      return item;
    };
    legend.append(key(side === 'left' ? 'remove' : 'add', side === 'left' ? 'Removed' : 'Added'), key('partial', 'Partly changed'));
    rail.appendChild(legend);
    const navHost = document.createElement('div');
    navHost.className = 'pmd-doc-diff-nav';
    const mount = document.createElement('div');
    mount.className = 'pmd-doc-diff-hidden-view';
    rail.append(navHost, mount);

    const rowsByText = side === 'left' ? this.leftRowsByText : this.rightRowsByText;
    const view: EditorView = new EditorView(mount, {
      state: EditorState.create({ doc }),
      editable: () => false,
      dispatchTransaction: (tr) => {
        if (tr.docChanged) return;
        view.updateState(view.state.apply(tr));
        if (tr.selectionSet) this.jumpToSelection(tr.doc, tr.selection.from, rowsByText, side);
      },
    });
    this.navViews.push(view);
    const other = (): NavigationPanel | null => this.navs[side === 'left' ? 'right' : 'left'];
    const pairs = side === 'left' ? this.pairLeftToRight : this.pairRightToLeft;
    const nav = new NavigationPanel(navHost, {
      readOnly: true,
      onClose: () => {},
      // Fold, unfold and depth changes carry over to the matching headings on
      // the other side, so the two outlines move as one.
      onCollapseChange: (pos, collapsed) => {
        const mate = pairs.get(pos);
        if (mate !== undefined) other()?.mirrorCollapsed(mate, collapsed);
      },
      onMaxLevelChange: (level) => other()?.mirrorMaxLevel(level),
    });
    this.navs[side] = nav;
    nav.attach(view);
    // Colour each entry by how its section differs. The panel rebuilds its
    // rows on every collapse / search / level change, so repaint whenever
    // the list changes rather than once.
    const statuses = outlineDiffStatuses(doc, side === 'left' ? this.leftMarksByText : this.rightMarksByText);
    const paint = (): void => {
      for (const li of navHost.querySelectorAll<HTMLElement>('li.pmd-nav-item[data-pos]')) {
        const status = li.classList.contains('pmd-nav-item-window') ? undefined : statuses.get(Number(li.dataset['pos']));
        if (status) li.dataset['diff'] = status;
        else delete li.dataset['diff'];
      }
    };
    const observer = new MutationObserver(paint);
    observer.observe(navHost, { childList: true, subtree: true });
    paint();
    const baseDestroy = view.destroy.bind(view);
    view.destroy = () => {
      observer.disconnect();
      nav.destroy();
      baseDestroy();
    };
    return rail;
  }

  /** Scroll the diff table to the row for the textblock at `pos`. */
  private jumpToSelection(
    doc: PMNode,
    pos: number,
    rowsByText: Map<string, HTMLElement[]>,
    side: 'left' | 'right',
  ): void {
    const $pos = doc.resolve(Math.min(pos, doc.content.size));
    let block: PMNode | null = $pos.parent.isTextblock ? $pos.parent : null;
    let blockPos = $pos.parent.isTextblock ? $pos.start() - 1 : -1;
    if (!block) {
      const after = $pos.nodeAfter;
      if (after) {
        const start = $pos.pos;
        after.descendants((n, off) => {
          if (block) return false;
          if (n.isTextblock) {
            block = n;
            blockPos = start + off;
            return false;
          }
          return true;
        });
        if (!block && after.isTextblock) {
          block = after;
          blockPos = start;
        }
      }
    }
    if (!block) return;
    const text = (block as PMNode).textContent.trim();
    let occurrence = 0;
    doc.descendants((n, p) => {
      if (p >= blockPos) return false;
      if (n.isTextblock && n.textContent.trim() === text) occurrence++;
      return !n.isTextblock;
    });
    const target = rowsByText.get(text)?.[occurrence];
    if (!target) return;
    // Land on the reading line (where the outlines' highlight follows), so the
    // entry you clicked stays the lit one instead of the follower picking a
    // neighbour.
    target.scrollIntoView({ block: 'start' });
    const table = target.closest<HTMLElement>('.pmd-doc-diff-table');
    if (table) table.scrollTop -= table.clientHeight * READING_LINE_FRACTION - 2;
    // Keep the entry that was clicked lit, and light its match on the other side.
    this.followPausedUntil = performance.now() + 400;
    const mate = (side === 'left' ? this.pairLeftToRight : this.pairRightToLeft).get(blockPos);
    if (mate !== undefined) this.navs[side === 'left' ? 'right' : 'left']?.setCaretHeading(mate, null, { fromScroll: true });
    target.classList.add('pmd-doc-diff-cell-highlight');
    window.setTimeout(() => target.classList.remove('pmd-doc-diff-cell-highlight'), 900);
  }

  private buildRow(row: DiffRow): HTMLElement {
    const rowEl = document.createElement('div');
    rowEl.className = 'pmd-doc-diff-row';
    rowEl.setAttribute('role', 'row');
    const left = this.buildCell(row.left, 'left');
    const right = this.buildCell(row.right, 'right');
    rowEl.append(left, right);
    const anchor = (cell: HTMLElement): number | null =>
      cell.dataset['pos'] !== undefined ? Number(cell.dataset['pos']) : null;
    this.rowAnchors.push({ left: anchor(left), right: anchor(right) });
    return rowEl;
  }

  private buildCell(cell: DiffRow['left'], side: 'left' | 'right'): HTMLElement {
    const el = document.createElement('div');
    el.className = `pmd-doc-diff-cell pmd-doc-diff-cell-${side} pmd-doc-diff-cell-${cell.type}`;
    el.setAttribute('role', 'cell');
    if (cell.type !== 'blank') {
      const marker = document.createElement('span');
      marker.className = 'pmd-doc-diff-marker';
      marker.setAttribute('aria-hidden', 'true');
      marker.textContent = cell.type === 'add' ? '+' : cell.type === 'remove' ? '−' : ' ';
      const text = document.createElement('span');
      text.className = 'pmd-doc-diff-text';
      if (cell.segments) {
        for (const seg of cell.segments) {
          if (!seg.changed) {
            text.append(seg.text);
            continue;
          }
          const word = document.createElement(cell.type === 'add' ? 'ins' : 'del');
          word.className = 'pmd-doc-diff-word';
          word.textContent = seg.text;
          text.appendChild(word);
        }
      } else {
        text.textContent = cell.text;
      }
      el.append(marker, text);

      const rowsByText = side === 'left' ? this.leftRowsByText : this.rightRowsByText;
      const key = cell.text.trim();
      const list = rowsByText.get(key);
      // The Nth row with this text is the Nth textblock with it in the document.
      const at = this.posIndex[side].get(key)?.[list ? list.length : 0];
      if (at !== undefined) el.dataset['pos'] = String(at);
      if (list) list.push(el);
      else rowsByText.set(key, [el]);
      const marksByText = side === 'left' ? this.leftMarksByText : this.rightMarksByText;
      const mark = cellMark(cell) ?? 'equal';
      const marks = marksByText.get(key);
      if (marks) marks.push(mark);
      else marksByText.set(key, [mark]);
    }
    return el;
  }
}

/** Each textblock's start position by its trimmed text, in document order. */
function textblockPositions(doc: PMNode): Map<string, number[]> {
  const out = new Map<string, number[]>();
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    const key = node.textContent.trim();
    const list = out.get(key);
    if (list) list.push(pos);
    else out.set(key, [pos]);
    return false;
  });
  return out;
}

/** Open the "Compare documents" dialog. Home-screen action; also
 *  reachable while a doc is open (neither file it compares becomes the
 *  live document). */
export function openDocDiff(preload?: { a?: DiffSide; b?: DiffSide }): Promise<void> {
  return new DocDiffModal(preload).done;
}
