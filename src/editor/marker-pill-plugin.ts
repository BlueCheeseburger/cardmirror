/**
 * Reading-position marker, drawn as a pill (fork).
 *
 * A marker is stored exactly as it always was: a red `Marked 2:15` /
 * `Marked at 2:15` run whose `font_color` carries the marker role (see
 * schema/reading-marker.ts). So `.cmir`, `.docx`, copy and paste, co-editing
 * and upstream CardMirror all see the same red text as before. Only the
 * editor's DRAWING changes, and only while `markerPill` is on:
 *
 *   - the marker's text is hidden and a small pill (a flag and the time)
 *     is drawn in its place;
 *   - the rest of the marker's card after it fades, showing how much of the
 *     card was left unread.
 *
 * Both are decorations, never document edits. Because the text is still
 * there (hidden), the caret is kept from wandering into it: the arrow keys
 * step over the whole marker, Backspace / Delete next to it remove it in
 * one go, a click that lands inside it is moved to its end, and typing
 * right after it does not pick up its red marker color.
 *
 * A run carrying the marker role whose text no longer reads as a marker
 * (typed into, half deleted) is left as plain red text, so the damage shows.
 */

import { Plugin, TextSelection, type EditorState, type Transaction } from 'prosemirror-state';
import { Decoration, DecorationSet, type EditorView } from 'prosemirror-view';
import type { Node as PMNode } from 'prosemirror-model';
import { settings } from './settings.js';
import { isMarkerText, READING_MARKER_TEXT_RE } from '../schema/reading-marker.js';
import { MARK_UNREAD_TOGGLE } from './mark-unread-plugin.js';

/** One marker in the document: its run's span and its text. */
export interface MarkerRun {
  from: number;
  to: number;
  text: string;
}

/** Every intact marker run in `doc` (adjacent marker text nodes joined; a
 *  run whose text no longer reads as a marker is left out). */
export function markerRunsIn(doc: PMNode): MarkerRun[] {
  const runs: MarkerRun[] = [];
  doc.descendants((node, pos) => {
    if (!node.isTextblock) return true;
    collectRuns(node, pos + 1, runs);
    return false;
  });
  return runs;
}

/** The intact marker runs of one textblock whose content starts at `start`. */
function collectRuns(block: PMNode, start: number, out: MarkerRun[]): void {
  let cur: MarkerRun | null = null;
  block.forEach((child, offset) => {
    const from = start + offset;
    if (isMarkerText(child)) {
      if (cur && cur.to === from) {
        cur.to = from + child.nodeSize;
        cur.text += child.text ?? '';
      } else {
        if (cur) pushIfIntact(cur, out);
        cur = { from, to: from + child.nodeSize, text: child.text ?? '' };
      }
    } else if (cur) {
      pushIfIntact(cur, out);
      cur = null;
    }
  });
  if (cur) pushIfIntact(cur, out);
}

function pushIfIntact(run: MarkerRun, out: MarkerRun[]): void {
  if (READING_MARKER_TEXT_RE.test(run.text)) out.push(run);
}

/** The intact marker runs in the textblock around `pos`. */
function runsAround(state: EditorState, pos: number): MarkerRun[] {
  const $pos = state.doc.resolve(pos);
  if (!$pos.parent.isTextblock) return [];
  const out: MarkerRun[] = [];
  collectRuns($pos.parent, $pos.start(), out);
  return out;
}

/** "2:15" from "Marked at 2:15" or "Marked 2:15". */
export function markerPillTime(text: string): string {
  return text.match(/\d{1,2}:\d{2}/)?.[0] ?? text;
}

/** What hovering the pill says. */
export function markerPillTitle(text: string): string {
  const time = markerPillTime(text);
  return /^Marked at /.test(text) ? `Marked ${time} into the speech` : `Marked at ${time} (clock time)`;
}

const FLAG_SVG =
  '<svg viewBox="0 0 16 16" aria-hidden="true"><path d="M3.5 1.5v13" stroke="currentColor" stroke-width="1.6" stroke-linecap="round"/><path d="M4.2 2.3h8.3l-2 3.1 2 3.1H4.2z" fill="currentColor"/></svg>';

function pillDom(text: string): HTMLElement {
  const el = document.createElement('span');
  el.className = 'pmd-marker-pill';
  el.contentEditable = 'false';
  el.title = markerPillTitle(text);
  el.setAttribute('aria-label', text);
  el.innerHTML = FLAG_SVG;
  const time = document.createElement('span');
  time.textContent = markerPillTime(text);
  el.appendChild(time);
  return el;
}

/** The fade over a card's body after its marker: the same stretch the
 *  "turn text after a mark red" option tints (card body and undertags
 *  after the first marker, bounded by the card). */
function fadeDecorations(doc: PMNode, runs: MarkerRun[]): Decoration[] {
  const decos: Decoration[] = [];
  if (runs.length === 0) return decos;
  const ends = new Set(runs.map((r) => r.to));
  doc.descendants((node, pos) => {
    const name = node.type.name;
    if (name !== 'card' && name !== 'analytic_unit') return true;
    let after = false;
    node.descendants((child, offset, parent) => {
      const from = pos + 1 + offset;
      const to = from + child.nodeSize;
      if (!child.isText) return true;
      if (!after) {
        if (isMarkerText(child) && ends.has(to)) after = true;
        return true;
      }
      if (isMarkerText(child)) return true;
      const inBody = parent?.type.name === 'card_body' || parent?.type.name === 'undertag';
      if (inBody) decos.push(Decoration.inline(from, to, { class: 'pmd-marker-faded' }));
      return true;
    });
    return false;
  });
  return decos;
}

/** The pill decorations for `doc` (ignoring the setting). Exported for tests. */
export function computeMarkerPillDecorations(doc: PMNode): Decoration[] {
  const runs = markerRunsIn(doc);
  const decos: Decoration[] = [];
  for (const run of runs) {
    decos.push(Decoration.inline(run.from, run.to, { class: 'pmd-marker-hidden' }));
    decos.push(
      Decoration.widget(run.from, () => pillDom(run.text), {
        side: 1,
        key: `marker-pill:${run.text}`,
        marks: [],
        ignoreSelection: true,
      }),
    );
  }
  decos.push(...fadeDecorations(doc, runs));
  return decos;
}

function build(doc: PMNode): DecorationSet {
  if (!settings.get('markerPill')) return DecorationSet.empty;
  return DecorationSet.create(doc, computeMarkerPillDecorations(doc));
}

function pillOn(): boolean {
  return settings.get('markerPill') !== false;
}

function moveTo(view: EditorView, pos: number): true {
  view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, pos)).scrollIntoView());
  return true;
}

/** The arrow keys, Backspace and Delete treat a marker as one piece. */
function handleKey(view: EditorView, event: KeyboardEvent): boolean {
  if (!pillOn() || event.shiftKey || event.altKey || event.ctrlKey || event.metaKey) return false;
  const sel = view.state.selection;
  if (!sel.empty) return false;
  const pos = sel.head;
  const runs = runsAround(view.state, pos);
  if (runs.length === 0) return false;
  switch (event.key) {
    case 'ArrowRight': {
      const run = runs.find((r) => pos >= r.from && pos < r.to);
      return run ? moveTo(view, run.to) : false;
    }
    case 'ArrowLeft': {
      const run = runs.find((r) => pos > r.from && pos <= r.to);
      return run ? moveTo(view, run.from) : false;
    }
    case 'Backspace': {
      const run = runs.find((r) => pos > r.from && pos <= r.to);
      if (!run || !view.editable) return false;
      view.dispatch(view.state.tr.delete(run.from, run.to).scrollIntoView());
      return true;
    }
    case 'Delete': {
      const run = runs.find((r) => pos >= r.from && pos < r.to);
      if (!run || !view.editable) return false;
      view.dispatch(view.state.tr.delete(run.from, run.to).scrollIntoView());
      return true;
    }
  }
  return false;
}

/** Typing right after a marker (or with the caret somehow inside it) must
 *  not take on the marker's red role: insert after the marker, without it. */
function handleTextInput(view: EditorView, from: number, to: number, text: string): boolean {
  if (!pillOn() || from !== to) return false;
  const run = runsAround(view.state, from).find((r) => from >= r.from && from <= r.to);
  if (!run) return false;
  const state = view.state;
  // Before the marker: an ordinary insert, unless the marker starts its
  // paragraph (the typed text would then take the marker's marks).
  if (from === run.from && state.doc.resolve(from).parentOffset > 0) return false;
  const at = from === run.from ? run.from : run.to;
  const marks = state.doc.resolve(at).marks().filter((m) => !(m.type.name === 'font_color' && m.attrs['role']));
  const tr = state.tr.setSelection(TextSelection.create(state.doc, at));
  tr.insert(at, state.schema.text(text, marks));
  view.dispatch(tr.scrollIntoView());
  return true;
}

export const markerPillPlugin: Plugin<DecorationSet> = new Plugin<DecorationSet>({
  state: {
    init(_config, state) {
      return build(state.doc);
    },
    apply(tr, prev, _old, newState) {
      if (tr.getMeta(MARK_UNREAD_TOGGLE) === undefined && !tr.docChanged) return prev;
      return build(newState.doc);
    },
  },
  // A click (or anything else) that leaves the caret inside a hidden marker
  // moves it to the marker's end, where it shows right after the pill.
  appendTransaction(trs: readonly Transaction[], _old: EditorState, state: EditorState) {
    if (!pillOn() || !trs.some((t) => t.selectionSet || t.docChanged)) return null;
    const sel = state.selection;
    if (!sel.empty || !(sel instanceof TextSelection)) return null;
    const run = runsAround(state, sel.head).find((r) => sel.head > r.from && sel.head < r.to);
    if (!run) return null;
    return state.tr.setSelection(TextSelection.create(state.doc, run.to));
  },
  props: {
    decorations(state) {
      return markerPillPlugin.getState(state);
    },
    handleKeyDown: handleKey,
    handleTextInput,
  },
});
