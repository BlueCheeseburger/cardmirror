// @vitest-environment jsdom
/**
 * Search Everything: a pasted file path opens on Enter (hidden: no hint, no
 * row). Main's resolver is faked; its rules are in tests/desktop/pasted-path.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';

const host = vi.hoisted(() => ({ resolved: new Map<string, string>(), asked: [] as string[] }));
vi.mock('../../src/editor/host/index.js', async (importOriginal) => {
  const mod = await importOriginal<typeof import('../../src/editor/host/index.js')>();
  return {
    ...mod,
    getElectronHost: () => ({
      resolvePastedPath: async (text: string) => {
        host.asked.push(text);
        return host.resolved.get(text) ?? null;
      },
    }),
  };
});
vi.mock('../../src/editor/toast.js', () => ({ showToast: vi.fn() }));

import type { EditorView } from 'prosemirror-view';
import { quickCardSearchUI } from '../../src/editor/quick-card-search-ui.js';
import { looksLikePastedPath } from '../../src/editor/pasted-path.js';
import { showToast } from '../../src/editor/toast.js';

const fakeView = { editable: true, focus: () => {}, hasFocus: () => false } as unknown as EditorView;
const input = (): HTMLInputElement => document.querySelector<HTMLInputElement>('.pmd-qcs-input')!;
function paste(q: string): void {
  input().value = q;
  input().dispatchEvent(new Event('input', { bubbles: true }));
}
const enter = (): void => {
  input().dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
};
const settle = async (): Promise<void> => {
  for (let i = 0; i < 4; i++) await new Promise((r) => setTimeout(r, 0));
};

let opened: Array<[string, string]>;
beforeEach(() => {
  opened = [];
  host.resolved.clear();
  host.asked = [];
  vi.mocked(showToast).mockClear();
  quickCardSearchUI.open({ view: fakeView, runCommand: () => {}, openFilePath: (p, n) => opened.push([p, n]) });
});
afterEach(() => {
  if (quickCardSearchUI.isOpen()) quickCardSearchUI.close();
  document.body.innerHTML = '';
});

describe('looksLikePastedPath', () => {
  it('a path to a .cmir / .docx / .cmir-journal, quoted or not', () => {
    for (const t of [
      '/Users/me/Dropbox/Neg/1NC.docx',
      'C:\\Users\\me\\1NC.cmir',
      '"/Neg files/1NC.docx"',
      "'/Neg files/1NC.docx'",
      'Neg/Backup.cmir-journal',
      '~/Dropbox/1NC.DOCX',
    ]) {
      expect(looksLikePastedPath(t), t).toBe(true);
    }
  });
  it('not an ordinary search', () => {
    for (const t of ['1NC.docx', 'nuclear war', 'f cap', '/Neg/notes.txt', '', 'a/b.docx\nmore']) {
      expect(looksLikePastedPath(t), t).toBe(false);
    }
  });
});

describe('Search Everything: Enter on a pasted path', () => {
  it('opens the file main resolves, and closes the bar', async () => {
    host.resolved.set('"/Neg files/1NC.docx"', '/Users/me/Dropbox/Neg files/1NC.docx');
    paste('"/Neg files/1NC.docx"');
    enter();
    await settle();
    expect(host.asked).toEqual(['"/Neg files/1NC.docx"']);
    expect(opened).toEqual([['/Users/me/Dropbox/Neg files/1NC.docx', '1NC.docx']]);
    expect(quickCardSearchUI.isOpen()).toBe(false);
  });

  it('a path that names no readable file: a toast, and the bar stays open', async () => {
    paste('/Neg/Missing.docx');
    enter();
    await settle();
    expect(opened).toEqual([]);
    expect(showToast).toHaveBeenCalledWith('Couldn\u2019t find "Missing.docx".');
    expect(quickCardSearchUI.isOpen()).toBe(true);
  });

  it('works after the file-search prefix too (f /Users/…/1AC.docx)', async () => {
    host.resolved.set('/Users/me/Downloads/1AC.docx', '/Users/me/Downloads/1AC.docx');
    paste('f /Users/me/Downloads/1AC.docx');
    enter();
    await settle();
    expect(host.asked).toEqual(['/Users/me/Downloads/1AC.docx']);
    expect(opened).toEqual([['/Users/me/Downloads/1AC.docx', '1AC.docx']]);
  });

  it('a loose path (no leading slash, backslashes) is passed to main as typed', async () => {
    host.resolved.set('Downloads\\1AC.docx', '/Users/me/Downloads/1AC.docx');
    paste('Downloads\\1AC.docx');
    enter();
    await settle();
    expect(opened).toEqual([['/Users/me/Downloads/1AC.docx', '1AC.docx']]);
  });

  it('no hint anywhere that a path can be opened', async () => {
    paste('f /Users/me/Downloads/1AC.docx');
    await settle();
    const text = document.querySelector('.pmd-quick-card-search')?.textContent ?? document.body.textContent ?? '';
    expect(text.toLowerCase()).not.toMatch(/paste|path|open file/);
  });

  it('ordinary searches never ask main', async () => {
    paste('1NC.docx');
    enter();
    await settle();
    expect(host.asked).toEqual([]);
  });
});

describe('Search Everything picking a header (linked copy from a file)', () => {
  it('a pasted path is left to the ordinary search there', async () => {
    quickCardSearchUI.close();
    quickCardSearchUI.open({ view: fakeView, runCommand: () => {}, openFilePath: (p, n) => opened.push([p, n]), transcludeMode: true });
    host.resolved.set('/Neg/1NC.docx', '/Users/me/Dropbox/Neg/1NC.docx');
    paste('/Neg/1NC.docx');
    enter();
    await settle();
    expect(host.asked).toEqual([]);
  });
});
