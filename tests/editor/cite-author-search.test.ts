// @vitest-environment jsdom
/**
 * Right-click a cite → "Search Cards by …": the cite-styled run under the
 * click, the author it names (year left off), and the menu item that opens
 * Search Everything with `e a <author>`.
 */
import { afterEach, describe, expect, it } from 'vitest';
import { EditorState } from 'prosemirror-state';
import { EditorView } from 'prosemirror-view';
import { schema, newHeadingId } from '../../src/schema/index.js';
import {
  textContextMenuPlugin,
  citeRunAt,
  authorSearchQueryForCite,
  setTextMenuSearchOpener,
} from '../../src/editor/text-context-menu-plugin.js';

const cite = schema.marks['cite_mark']!;

function mount(): EditorView {
  const n = schema.nodes;
  const doc = n['doc']!.createChecked(null, [
    n['card']!.createChecked(null, [
      n['tag']!.create({ id: newHeadingId() }, schema.text('Data is cooked')),
      n['card_body']!.create(null, [
        schema.text('Dr. Phillip W. '),
        schema.text('Magness ', [cite.create()]),
        schema.text('25', [cite.create()]),
        schema.text(', PhD, Senior Fellow'),
      ]),
    ]),
  ]);
  const container = document.createElement('div');
  document.body.appendChild(container);
  return new EditorView(container, { state: EditorState.create({ doc, plugins: [textContextMenuPlugin] }) });
}

/** Document position of the first occurrence of `needle`, plus `into`. */
function posOf(view: EditorView, needle: string, into = 0): number {
  let at = -1;
  view.state.doc.descendants((node, pos) => {
    if (at >= 0) return false;
    if (node.isText && node.text!.includes(needle)) at = pos + node.text!.indexOf(needle) + into;
    return true;
  });
  return at;
}

let view: EditorView;
afterEach(() => {
  view?.destroy();
  document.body.innerHTML = '';
  setTextMenuSearchOpener(null);
});

describe('cite → author search', () => {
  it('reads the whole cite run under the click, across differently split text', () => {
    view = mount();
    expect(citeRunAt(view, posOf(view, 'Magness', 2))).toBe('Magness 25');
    expect(citeRunAt(view, posOf(view, '25', 1))).toBe('Magness 25');
    expect(citeRunAt(view, posOf(view, 'Phillip', 2))).toBeNull();
    expect(citeRunAt(view, posOf(view, 'Senior', 2))).toBeNull();
  });

  it('leaves the year off, in any form', () => {
    expect(authorSearchQueryForCite('Magness 25')).toBe('e a magness');
    expect(authorSearchQueryForCite("Magness '25")).toBe('e a magness');
    expect(authorSearchQueryForCite('Magness 2025')).toBe('e a magness');
    expect(authorSearchQueryForCite('Stein et al. 23')).toBe('e a stein');
    expect(authorSearchQueryForCite('de la Cruz ’19')).toBe('e a de la cruz');
    expect(authorSearchQueryForCite('25')).toBeNull();
  });

  it('the right-click menu offers it on a cite, and it opens the search', () => {
    view = mount();
    const opened: string[] = [];
    setTextMenuSearchOpener((q) => opened.push(q));
    const pos = posOf(view, 'Magness', 2);
    view.posAtCoords = () => ({ pos, inside: -1 });
    view.dom.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX: 5, clientY: 5 }));
    const items = [...document.querySelectorAll<HTMLButtonElement>('.pmd-nav-context-item')];
    const search = items.find((b) => b.textContent === 'Search Cards by Magness');
    expect(search).toBeDefined();
    search!.click();
    expect(opened).toEqual(['e a magness']);
  });

  it('plain text gets no such item', () => {
    view = mount();
    setTextMenuSearchOpener(() => {});
    const pos = posOf(view, 'Senior', 2);
    view.posAtCoords = () => ({ pos, inside: -1 });
    view.dom.dispatchEvent(new MouseEvent('contextmenu', { bubbles: true, cancelable: true, button: 2, clientX: 5, clientY: 5 }));
    const labels = [...document.querySelectorAll('.pmd-nav-context-item')].map((b) => b.textContent);
    expect(labels).toHaveLength(3);
    expect(labels.some((l) => l?.startsWith('Search'))).toBe(false);
  });
});
