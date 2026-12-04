// @vitest-environment jsdom
/**
 * Search Everything: when no file outside the excluded folders matches, the
 * excluded folders are searched too, behind a "Show N results from excluded
 * folders" row that opens and closes like a dropdown (fork, 2026-12-02).
 */

import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const hostState = vi.hoisted(() => ({
  files: [] as Array<{ path: string; relPath: string; mtimeMs: number; size: number }>,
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

import type { EditorView } from 'prosemirror-view';
import { quickCardSearchUI } from '../../src/editor/quick-card-search-ui.js';
import { settings } from '../../src/editor/settings.js';

const fakeView = { editable: true, focus: () => {}, hasFocus: () => false } as unknown as EditorView;
const input = (): HTMLInputElement => document.querySelector<HTMLInputElement>('.pmd-qcs-input')!;
function type(q: string): void {
  input().value = q;
  input().dispatchEvent(new Event('input', { bubbles: true }));
}
const press = (key: string): void => {
  input().dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
};
const settle = async (): Promise<void> => {
  for (let i = 0; i < 6; i++) await new Promise((r) => setTimeout(r, 0));
};
const rows = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('.pmd-qcs-row')];
const rowTexts = (): string[] => rows().map((r) => r.querySelector('.pmd-qcs-row-name')?.textContent ?? '');
const sections = (): string[] => [...document.querySelectorAll('.pmd-qcs-section')].map((e) => e.textContent ?? '');
const hints = (): string => document.querySelector('.pmd-qcs-hints')?.textContent ?? '';

let opened: string[];
beforeEach(() => {
  hostState.files = [
    { path: '/root/Neg/Cap K.cmir', relPath: 'Neg/Cap K.cmir', mtimeMs: 5, size: 1 },
    { path: '/root/Old/Cap Bad 2019.docx', relPath: 'Old/Cap Bad 2019.docx', mtimeMs: 4, size: 1 },
    { path: '/root/Old/Cap Good 2019.docx', relPath: 'Old/Cap Good 2019.docx', mtimeMs: 3, size: 1 },
  ];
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

describe('excluded folders in file search', () => {
  it('a match outside the excluded folders: no offer', async () => {
    type('f cap k');
    await settle();
    expect(rowTexts()).toEqual(['Cap K']);
    expect(document.querySelector('.pmd-qcs-row-excludedtoggle')).toBeNull();
  });

  it('no match: a closed "Show N results" row; Enter opens it, Enter again closes it', async () => {
    type('f cap 2019');
    await settle();
    expect(sections()).toEqual(['No matching files outside your excluded folders']);
    expect(rowTexts()).toEqual(['▸ Show 2 results from excluded folders']);
    expect(hints()).toContain('↵ show');
    expect(hints()).not.toContain('tags');
    press('Enter');
    await settle();
    expect(rowTexts()).toEqual([
      '▾ Hide 2 results from excluded folders',
      'Cap Bad 2019',
      'Cap Good 2019',
    ]);
    // Dimmed, and no exclude button on files that are already excluded.
    const files = rows().slice(1);
    expect(files.every((r) => r.classList.contains('pmd-qcs-row-excluded'))).toBe(true);
    expect(files.some((r) => r.querySelector('.pmd-qcs-exclude'))).toBe(false);
    expect(hints()).toContain('↵ hide');
    press('Enter');
    await settle();
    expect(rowTexts()).toEqual(['▸ Show 2 results from excluded folders']);
  });

  it('an excluded file, once shown, opens like any file', async () => {
    type('f bad 2019');
    await settle();
    press('Enter');
    await settle();
    press('ArrowDown');
    press('Enter');
    await settle();
    expect(opened).toEqual(['/root/Old/Cap Bad 2019.docx']);
  });

  it('works in the everything search too, after the other results', async () => {
    type('good 2019');
    await settle();
    const texts = rowTexts();
    // The excluded-folders row, then (nothing else matched) the Logos offer.
    expect(texts.slice(-2)).toEqual(['▸ Show 1 result from excluded folders', 'Search Logos for “good 2019”']);
  });

  it('nothing excluded, or nothing in the excluded folders either: no offer', async () => {
    type('f zebra');
    await settle();
    expect(document.querySelector('.pmd-qcs-row-excludedtoggle')).toBeNull();
    settings.set('fileSearchExclusions', []);
    type('f nothing here');
    await settle();
    expect(document.querySelector('.pmd-qcs-row-excludedtoggle')).toBeNull();
  });

  it('a new search starts closed', async () => {
    type('f cap 2019');
    await settle();
    press('Enter');
    await settle();
    expect(rowTexts()[0]).toContain('Hide');
    type('f good 2019');
    await settle();
    expect(rowTexts()).toEqual(['▸ Show 1 result from excluded folders']);
  });
});
