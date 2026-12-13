// @vitest-environment jsdom
/**
 * A reading-position marker drawn as a pill (marker-pill-plugin.ts): the
 * pill and the fade are drawing only. The stored marker is the same red
 * "Marked 2:15" run as always, so .cmir and .docx round-trip it unchanged
 * (and upstream CardMirror reads it as before). The caret treats the
 * hidden marker text as one piece.
 */
import { afterEach, beforeEach, describe, expect, it } from 'vitest';
import { EditorState, TextSelection } from 'prosemirror-state';
import { EditorView } from 'prosemirror-view';
import type { Node as PMNode } from 'prosemirror-model';
import { schema, newHeadingId } from '../../src/schema/index.js';
import { READING_MARKER_COLOR, READING_MARKER_ROLE } from '../../src/editor/reading-marker.js';
import { isMarkerText } from '../../src/schema/reading-marker.js';
import {
  computeMarkerPillDecorations,
  markerPillPlugin,
  markerPillTime,
  markerPillTitle,
  markerRunsIn,
} from '../../src/editor/marker-pill-plugin.js';
import { settings } from '../../src/editor/settings.js';
import { serializeNative, parseNative, toDocx, fromDocxFull } from '../../src/index.js';

const MARKER = 'Marked at 2:15';
const fontColor = schema.marks['font_color']!;
const hl = schema.marks['highlight']!;
const markerText = (text = MARKER): PMNode =>
  schema.text(text, [fontColor.create({ color: READING_MARKER_COLOR, role: READING_MARKER_ROLE })]);

function makeDoc(): PMNode {
  const n = schema.nodes;
  return n['doc']!.createChecked(null, [
    n['card']!.createChecked(null, [
      n['tag']!.create({ id: newHeadingId() }, schema.text('Data is cooked')),
      n['card_body']!.create(null, [
        schema.text('Read part. '),
        markerText(),
        schema.text('Unread part '),
        schema.text('highlighted', [hl.create({ color: 'cyan' })]),
      ]),
      n['card_body']!.create(null, schema.text('Next paragraph')),
    ]),
    n['card']!.createChecked(null, [
      n['tag']!.create({ id: newHeadingId() }, schema.text('Another card')),
      n['card_body']!.create(null, schema.text('Not faded')),
    ]),
  ]);
}

/** Where the text `needle` starts (plus `into`). */
function posOf(doc: PMNode, needle: string, into = 0): number {
  let at = -1;
  doc.descendants((node, pos) => {
    if (at >= 0) return false;
    if (node.isText && node.text!.includes(needle)) at = pos + node.text!.indexOf(needle) + into;
    return true;
  });
  return at;
}

let view: EditorView;
function mount(doc = makeDoc()): EditorView {
  const el = document.createElement('div');
  document.body.appendChild(el);
  view = new EditorView(el, { state: EditorState.create({ doc, plugins: [markerPillPlugin] }) });
  return view;
}
function caret(pos: number): void {
  view.dispatch(view.state.tr.setSelection(TextSelection.create(view.state.doc, pos)));
}
function key(k: string): boolean {
  const e = new KeyboardEvent('keydown', { key: k });
  return view.someProp('handleKeyDown', (f) => f(view, e)) ?? false;
}
const markerRange = (): { from: number; to: number } => {
  const r = markerRunsIn(view.state.doc)[0]!;
  return { from: r.from, to: r.to };
};

beforeEach(() => settings.set('markerPill', true));
afterEach(() => {
  view?.destroy();
  document.body.innerHTML = '';
  settings.set('markerPill', true);
});

describe('marker pill: drawing', () => {
  it('draws a pill with the time in place of the marker text, which is hidden', () => {
    mount();
    const pill = view.dom.querySelector('.pmd-marker-pill') as HTMLElement;
    expect(pill).not.toBeNull();
    expect(pill.textContent).toBe('2:15');
    expect(pill.title).toBe('Marked 2:15 into the speech');
    expect(view.dom.querySelector('.pmd-marker-hidden')!.textContent).toBe(MARKER);
  });

  it('fades the rest of the marked card only', () => {
    const doc = makeDoc();
    const faded = computeMarkerPillDecorations(doc)
      .filter((d) => (d as unknown as { type: { attrs?: { class?: string } } }).type.attrs?.class === 'pmd-marker-faded')
      .map((d) => doc.textBetween(d.from, d.to));
    expect(faded).toEqual(['Unread part ', 'highlighted', 'Next paragraph']);
  });

  it('a damaged marker stays plain red text, and the setting turns the pill off', () => {
    expect(markerRunsIn(makeDoc())).toHaveLength(1);
    const n = schema.nodes;
    const damaged = n['doc']!.createChecked(null, [
      n['card']!.createChecked(null, [
        n['tag']!.create({ id: newHeadingId() }, schema.text('T')),
        n['card_body']!.create(null, [markerText('Marked at 2:1x')]),
      ]),
    ]);
    expect(markerRunsIn(damaged)).toHaveLength(0);
    settings.set('markerPill', false);
    mount();
    expect(view.dom.querySelector('.pmd-marker-pill')).toBeNull();
    expect(view.dom.querySelector('.pmd-marker-faded')).toBeNull();
  });

  it('labels the clock-time form too', () => {
    expect(markerPillTime('Marked 7:32')).toBe('7:32');
    expect(markerPillTitle('Marked 7:32')).toBe('Marked at 7:32 (clock time)');
  });
});

describe('marker pill: the caret treats the marker as one piece', () => {
  it('the arrow keys step over it', () => {
    mount();
    const { from, to } = markerRange();
    caret(from);
    expect(key('ArrowRight')).toBe(true);
    expect(view.state.selection.head).toBe(to);
    expect(key('ArrowLeft')).toBe(true);
    expect(view.state.selection.head).toBe(from);
  });

  it('Backspace after it and Delete before it remove the whole marker', () => {
    mount();
    caret(markerRange().to);
    expect(key('Backspace')).toBe(true);
    expect(markerRunsIn(view.state.doc)).toHaveLength(0);
    expect(view.state.doc.textContent).toContain('Read part. Unread part');

    mount();
    caret(markerRange().from);
    expect(key('Delete')).toBe(true);
    expect(markerRunsIn(view.state.doc)).toHaveLength(0);
  });

  it('a caret placed inside it moves to its end', () => {
    mount();
    const { from, to } = markerRange();
    caret(from + 4);
    expect(view.state.selection.head).toBe(to);
  });

  it('typing right after it does not take on the marker', () => {
    mount();
    caret(markerRange().to);
    const handled = view.someProp('handleTextInput', (f) => f(view, view.state.selection.from, view.state.selection.to, 'X', () => view.state.tr));
    expect(handled).toBe(true);
    expect(markerRunsIn(view.state.doc)).toHaveLength(1);
    const x = view.state.doc.nodeAt(posOf(view.state.doc, 'XUnread'))!;
    expect(isMarkerText(x)).toBe(false);
    expect(x.text!.startsWith('X')).toBe(true);
  });
});

describe('marker pill: the file keeps the red "Marked" text', () => {
  it('.cmir round-trips the marker unchanged', () => {
    const back = parseNative(serializeNative(makeDoc())).doc;
    const node = back.nodeAt(posOf(back, MARKER))!;
    expect(node.text).toBe(MARKER);
    expect(isMarkerText(node)).toBe(true);
    expect(node.marks.find((m) => m.type.name === 'font_color')!.attrs['color']).toBe(READING_MARKER_COLOR);
  });

  it('.docx writes the marker as red text and reads it back as a marker', async () => {
    const bytes = await toDocx(makeDoc());
    const { Docx } = await import('../../src/index.js');
    const xml = (await (await Docx.load(bytes)).readText('word/document.xml'))!;
    expect(xml).toContain(MARKER);
    expect(xml).toMatch(/<w:color w:val="FF0000"\/>[\s\S]{0,200}Marked at 2:15/);
    const back = (await fromDocxFull(bytes)).doc;
    expect(markerRunsIn(back).map((r) => r.text)).toEqual([MARKER]);
  });
});
