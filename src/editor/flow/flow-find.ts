/**
 * Find in the flow (⌘F while the flow has focus). The same floating bar as a
 * document's Find, built from its classes: match case, whole word, a count,
 * previous / next, and the matches listed in context. It searches every tab;
 * a match is a cell.
 */

import { setIcon, type IconName } from '../icons.js';
import { parseCellKey, type CellPos, type FlowDoc } from './flow-model.js';

export interface FlowFindMatch extends CellPos {
  sheetId: string;
  sheetName: string;
  text: string;
  /** Where in the text the first hit is. */
  at: number;
}

export interface FlowFindOptions {
  matchCase: boolean;
  wholeWord: boolean;
}

export interface FlowFindHost {
  getDoc(): FlowDoc | null;
  /** The cell element of the tab on screen. */
  cellEl(row: number, col: number): HTMLElement | null;
  /** Show the match's tab and select its cell, leaving focus in the bar. */
  goTo(match: FlowFindMatch): void;
  /** Put focus back in the flow. */
  done(): void;
}

function matcher(query: string, opts: FlowFindOptions): RegExp {
  const escaped = query.replace(/[.*+?^${}()|[\]\\]/g, '\\$&');
  const body = opts.wholeWord ? `(?<![\\p{L}\\p{N}])${escaped}(?![\\p{L}\\p{N}])` : escaped;
  return new RegExp(body, opts.matchCase ? 'gu' : 'giu');
}

/** Cells that hold `query`: tab by tab, each read across then down. */
export function findInFlow(doc: FlowDoc, query: string, opts: FlowFindOptions): FlowFindMatch[] {
  if (!query) return [];
  const re = matcher(query, opts);
  const out: FlowFindMatch[] = [];
  for (const sheet of doc.sheets) {
    const found: FlowFindMatch[] = [];
    for (const [key, cell] of Object.entries(sheet.cells)) {
      const pos = parseCellKey(key);
      re.lastIndex = 0;
      const hit = pos && cell.text ? re.exec(cell.text) : null;
      if (pos && hit) found.push({ ...pos, sheetId: sheet.id, sheetName: sheet.name, text: cell.text, at: hit.index });
    }
    out.push(...found.sort((a, b) => a.row - b.row || a.col - b.col));
  }
  return out;
}

const SNIPPET_PAD = 30;
const HIGHLIGHT = 'pmd-flow-find';
const HIGHLIGHT_CURRENT = 'pmd-flow-find-current';

let host: FlowFindHost | null = null;
let root: HTMLElement | null = null;
let input!: HTMLInputElement;
let caseBox!: HTMLInputElement;
let wordBox!: HTMLInputElement;
let countEl!: HTMLElement;
let prevBtn!: HTMLButtonElement;
let nextBtn!: HTMLButtonElement;
let expandBtn!: HTMLButtonElement;
let panel!: HTMLElement;
let list!: HTMLElement;
let matches: FlowFindMatch[] = [];
let current = -1;

const el = <K extends keyof HTMLElementTagNameMap>(tag: K, cls: string, text?: string): HTMLElementTagNameMap[K] => {
  const e = document.createElement(tag);
  e.className = cls;
  if (text !== undefined) e.textContent = text;
  return e;
};

const options = (): FlowFindOptions => ({ matchCase: caseBox.checked, wholeWord: wordBox.checked });

export function flowFindIsOpen(): boolean {
  return !!root && !root.hidden;
}

export function openFlowFind(h: FlowFindHost): void {
  host = h;
  if (!root) build();
  root!.hidden = false;
  search(false);
  input.focus();
  input.select();
}

export function closeFlowFind(refocus = true): void {
  if (!root || root.hidden) return;
  root.hidden = true;
  matches = [];
  paint();
  if (refocus) host?.done();
}

/** The flow was redrawn or changed: recount and re-highlight. */
export function refreshFlowFind(): void {
  if (flowFindIsOpen()) search(false);
}

/** Search again; `jump` moves to the first match. */
function search(jump: boolean): void {
  const doc = host?.getDoc();
  const was = matches[current];
  matches = doc ? findInFlow(doc, input.value, options()) : [];
  current = was ? matches.findIndex((m) => m.sheetId === was.sheetId && m.row === was.row && m.col === was.col) : -1;
  if (jump || (current < 0 && matches.length)) current = matches.length ? 0 : -1;
  if (jump && current >= 0) host?.goTo(matches[current]!);
  update();
}

function step(delta: 1 | -1): void {
  if (!matches.length) return;
  current = (current + delta + matches.length) % matches.length;
  host?.goTo(matches[current]!);
  update();
}

function update(): void {
  countEl.textContent = `${current + 1} of ${matches.length}`;
  prevBtn.disabled = nextBtn.disabled = !matches.length;
  renderList();
  paint();
}

/** Mark the hits in the cells on screen (the CSS highlight API: the text
 *  nodes stay as they are). */
function paint(): void {
  const registry = typeof CSS !== 'undefined' ? CSS.highlights : undefined;
  if (!registry) return;
  registry.delete(HIGHLIGHT);
  registry.delete(HIGHLIGHT_CURRENT);
  const doc = host?.getDoc();
  if (!doc || !matches.length) return;
  const others: Range[] = [];
  const active: Range[] = [];
  matches.forEach((m, i) => {
    if (m.sheetId !== doc.activeSheet) return;
    const node = host!.cellEl(m.row, m.col)?.firstChild;
    if (!node || node.nodeType !== Node.TEXT_NODE) return;
    const re = matcher(input.value, options());
    for (const hit of (node.textContent ?? '').matchAll(re)) {
      const range = document.createRange();
      range.setStart(node, hit.index);
      range.setEnd(node, hit.index + hit[0].length);
      (i === current ? active : others).push(range);
    }
  });
  registry.set(HIGHLIGHT, new Highlight(...others));
  registry.set(HIGHLIGHT_CURRENT, new Highlight(...active));
}

function renderList(): void {
  if (panel.hidden) return;
  list.replaceChildren();
  if (!matches.length) {
    list.appendChild(el('div', 'pmd-find-results-empty', input.value ? 'No matches' : 'Type to search'));
    return;
  }
  matches.forEach((m, i) => {
    const row = el('button', 'pmd-find-result-row');
    row.type = 'button';
    row.dataset['active'] = i === current ? 'true' : 'false';
    row.appendChild(el('span', 'pmd-find-result-category pmd-find-result-category-tag', m.sheetName));
    const snippet = el('span', 'pmd-find-result-snippet');
    const start = Math.max(0, m.at - SNIPPET_PAD);
    const end = m.at + input.value.length;
    snippet.append(
      el('span', 'pmd-find-result-snippet-before', `${start ? '…' : ''}${m.text.slice(start, m.at)}`),
      el('span', 'pmd-find-result-snippet-match', m.text.slice(m.at, end)),
      el('span', 'pmd-find-result-snippet-after', `${m.text.slice(end, end + SNIPPET_PAD)}${m.text.length > end + SNIPPET_PAD ? '…' : ''}`),
    );
    row.appendChild(snippet);
    row.addEventListener('click', () => {
      current = i;
      host?.goTo(m);
      update();
    });
    list.appendChild(row);
  });
  list.querySelector<HTMLElement>('[data-active="true"]')?.scrollIntoView?.({ block: 'nearest' });
}

function build(): void {
  root = el('div', 'pmd-find-bar pmd-flow-find');
  const row = el('div', 'pmd-find-row');
  input = el('input', 'pmd-find-input');
  input.type = 'text';
  input.placeholder = 'Find';
  input.setAttribute('aria-label', 'Find in the flow');
  row.appendChild(input);
  const toggle = (cls: string, label: string, title: string): HTMLInputElement => {
    const wrap = el('label', `pmd-find-toggle ${cls}`);
    wrap.title = title;
    const box = document.createElement('input');
    box.type = 'checkbox';
    box.addEventListener('change', () => search(true));
    wrap.append(box, el('span', '', label));
    row.appendChild(wrap);
    return box;
  };
  caseBox = toggle('pmd-find-case', 'Aa', 'Match case');
  wordBox = toggle('pmd-find-word', 'W', 'Whole word');
  countEl = el('span', 'pmd-find-count', '0 of 0');
  row.appendChild(countEl);
  const iconButton = (icon: IconName, title: string, run: () => void): HTMLButtonElement => {
    const b = el('button', 'pmd-find-icon-btn');
    b.type = 'button';
    setIcon(b, icon);
    b.title = title;
    b.setAttribute('aria-label', title);
    b.addEventListener('mousedown', (e) => e.preventDefault());
    b.addEventListener('click', run);
    row.appendChild(b);
    return b;
  };
  prevBtn = iconButton('chevron-left', 'Previous match', () => step(-1));
  nextBtn = iconButton('chevron-right', 'Next match', () => step(1));
  expandBtn = iconButton('chevron-down', 'Show matches in context', () => {
    panel.hidden = !panel.hidden;
    expandBtn.setAttribute('aria-pressed', panel.hidden ? 'false' : 'true');
    setIcon(expandBtn, panel.hidden ? 'chevron-down' : 'chevron-up');
    // Hung under the bar, as the document Find's list is.
    const box = root!.getBoundingClientRect();
    panel.style.top = `${box.bottom + 6}px`;
    panel.style.right = `${window.innerWidth - box.right}px`;
    panel.style.width = `${box.width}px`;
    renderList();
  });
  expandBtn.classList.add('pmd-find-expand');
  expandBtn.setAttribute('aria-pressed', 'false');
  iconButton('close', 'Close find', () => closeFlowFind()).classList.add('pmd-find-close');
  root.appendChild(row);
  panel = el('div', 'pmd-find-results-panel');
  panel.hidden = true;
  list = el('div', 'pmd-find-results-list');
  panel.appendChild(list);
  root.appendChild(panel);

  input.addEventListener('input', () => search(true));
  root.addEventListener('keydown', (e) => {
    // Typing here is text, never a flow or document command.
    e.stopPropagation();
    const mod = e.metaKey || e.ctrlKey;
    if (e.key === 'Escape') {
      e.preventDefault();
      closeFlowFind();
    } else if (e.key === 'Enter' && e.target === input) {
      e.preventDefault();
      step(e.shiftKey ? -1 : 1);
    } else if (mod && e.key.toLowerCase() === 'f') {
      e.preventDefault();
      input.select();
    }
  });
  document.body.appendChild(root);
}
