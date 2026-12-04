// @vitest-environment jsdom
/**
 * Search Everything when a search comes up empty (fork, 2026-12-04):
 *  - "Did you mean": file names a typo or two away;
 *  - "Search Logos for …" at the end of an everything search with no match;
 *  - card search's "Show N cards from excluded folders".
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const hostState = vi.hoisted(() => ({
  files: [] as Array<{ path: string; relPath: string; mtimeMs: number; size: number }>,
  taglines: {} as Record<string, import('../../src/editor/tagline-search.js').TaglineRecord>,
}));

vi.mock('../../src/editor/host/index.js', async (importOriginal) => {
  const mod = await importOriginal<typeof import('../../src/editor/host/index.js')>();
  return { ...mod, getElectronHost: () => ({ readFileAtPath: async () => null }) };
});
vi.mock('../../src/editor/file-search-client.js', async () => {
  const { makeFakeFileIndexClient } = await import('./_fake-file-index.js');
  return {
    getFileIndexClient: async () => makeFakeFileIndexClient(hostState),
    setFileIndexClientForTests: () => {},
  };
});
vi.mock('../../src/editor/logos-search.js', async (importOriginal) => {
  const mod = await importOriginal<typeof import('../../src/editor/logos-search.js')>();
  return { ...mod, searchLogos: vi.fn(async () => []) };
});
vi.mock('../../src/editor/toast.js', () => ({ showToast: vi.fn() }));

import type { Node as PMNode } from 'prosemirror-model';
import type { EditorView } from 'prosemirror-view';
import { schema, newHeadingId } from '../../src/schema/index.js';
import { extractTaglines } from '../../src/editor/tagline-search.js';
import { quickCardSearchUI } from '../../src/editor/quick-card-search-ui.js';
import { settings } from '../../src/editor/settings.js';

const n = schema.nodes;
const cardDoc = (tag: string, cite: string): PMNode =>
  n['doc']!.createChecked(null, [
    n['card']!.createChecked(null, [
      n['tag']!.create({ id: newHeadingId() }, schema.text(tag)),
      n['cite_paragraph']!.create(null, schema.text(cite, [schema.marks['cite_mark']!.create()])),
      n['card_body']!.create(null, schema.text('body words here')),
    ]),
  ]);

const fakeView = { editable: true, focus: () => {}, hasFocus: () => false } as unknown as EditorView;
const input = (): HTMLInputElement => document.querySelector<HTMLInputElement>('.pmd-qcs-input')!;
function type(q: string): void {
  input().value = q;
  input().dispatchEvent(new Event('input', { bubbles: true }));
}
const press = (key: string): void => {
  input().dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
};
/** Let the searches land, including "Did you mean", which waits for typing
 *  to pause (250 ms). */
const settle = async (): Promise<void> => {
  for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
  await new Promise((r) => setTimeout(r, 300));
  for (let i = 0; i < 8; i++) await new Promise((r) => setTimeout(r, 0));
};
const rowTexts = (): string[] =>
  [...document.querySelectorAll('.pmd-qcs-row')].map((r) => r.querySelector('.pmd-qcs-row-name')?.textContent ?? '');
const sections = (): string[] => [...document.querySelectorAll('.pmd-qcs-section')].map((e) => e.textContent ?? '');
const hints = (): string => document.querySelector('.pmd-qcs-hints')?.textContent ?? '';

let opened: string[];
beforeEach(() => {
  hostState.files = [
    { path: '/root/Neg/Cap K.cmir', relPath: 'Neg/Cap K.cmir', mtimeMs: 5, size: 1 },
    { path: '/root/Aff/Warming DA AT.docx', relPath: 'Aff/Warming DA AT.docx', mtimeMs: 4, size: 1 },
    { path: '/root/Old/Zebra Mussels.cmir', relPath: 'Old/Zebra Mussels.cmir', mtimeMs: 3, size: 1 },
  ];
  hostState.taglines = {
    '/root/Neg/Cap K.cmir': extractTaglines(cardDoc('Capitalism causes extinction', 'Smith 21')),
    '/root/Old/Zebra Mussels.cmir': extractTaglines(cardDoc('Zebra mussels wreck the lakes', 'Lee 19')),
  };
  settings.set('fileSearchRoots', ['/root']);
  settings.set('fileSearchExclusions', ['/root/Old']);
  opened = [];
  quickCardSearchUI.open({ view: fakeView, runCommand: () => {}, openFilePath: (p) => opened.push(p) });
});
afterEach(() => {
  if (quickCardSearchUI.isOpen()) quickCardSearchUI.close();
  settings.set('fileSearchExclusions', []);
  document.body.innerHTML = '';
});

describe('Did you mean', () => {
  it('a typo in a file search suggests the file, which opens on Enter', async () => {
    type('f cpa k');
    await settle();
    expect(sections()).toEqual(['No matching files. Did you mean:']);
    expect(rowTexts()).toEqual(['Cap K']);
    press('Enter');
    await settle();
    expect(opened).toEqual(['/root/Neg/Cap K.cmir']);
  });

  it('in the everything search too, when nothing else matches', async () => {
    type('warmng da');
    await settle();
    expect(rowTexts()[0]).toBe('Warming DA AT');
    expect(sections()[0]).toBe('No matching files. Did you mean:');
  });

  it('no suggestion when the file search found something, or nothing is close', async () => {
    type('f cap k');
    await settle();
    expect(sections()).toEqual([]);
    type('f qqqqq');
    await settle();
    expect(rowTexts()).toEqual([]);
  });

  it('files in excluded folders are not suggested', async () => {
    type('f zebar');
    await settle();
    expect(rowTexts().some((t) => t.includes('Zebra'))).toBe(false);
  });
});

describe('Search Logos for …', () => {
  it('ends an everything search that matched nothing; Enter switches to the Logos search', async () => {
    type('qqqqq zzzzz');
    await settle();
    expect(rowTexts()).toEqual(['Search Logos for “qqqqq zzzzz”']);
    expect(sections()).toEqual(['No matches']);
    expect(hints()).toContain('↵ search Logos');
    press('Enter');
    await settle();
    expect(input().value).toBe('e g qqqqq zzzzz');
  });

  it('not when something matched, and not in the file search', async () => {
    type('cap k');
    await settle();
    expect(rowTexts().some((t) => t.startsWith('Search Logos'))).toBe(false);
    type('f qqqqq zzzzz');
    await settle();
    expect(rowTexts().some((t) => t.startsWith('Search Logos'))).toBe(false);
  });

  it('comes after a "Did you mean"', async () => {
    type('cpa k');
    await settle();
    const texts = rowTexts();
    expect(texts[0]).toBe('Cap K');
    expect(texts.at(-1)).toBe('Search Logos for “cpa k”');
  });
});

describe('card search: cards in excluded folders', () => {
  it('no card matched: "Show N cards from excluded folders", Enter lists them dimmed', async () => {
    type('q zebra mussels');
    await settle();
    expect(sections()).toEqual(['No matching cards outside your excluded folders']);
    expect(rowTexts()).toEqual(['▸ Show 1 card from excluded folders']);
    press('Enter');
    await settle();
    expect(rowTexts()).toEqual(['▾ Hide 1 card from excluded folders', 'Zebra mussels wreck the lakes']);
    const row = [...document.querySelectorAll('.pmd-qcs-row')][1]!;
    expect(row.classList.contains('pmd-qcs-row-excluded')).toBe(true);
  });

  it('a card that matches outside the excluded folders: no offer', async () => {
    type('q capitalism');
    await settle();
    expect(rowTexts()).toEqual(['Capitalism causes extinction']);
    expect(document.querySelector('.pmd-qcs-row-excludedtoggle')).toBeNull();
  });

  it('works under e q as well', async () => {
    type('e q zebra');
    await settle();
    expect(rowTexts()).toEqual(['▸ Show 1 card from excluded folders']);
  });
});
