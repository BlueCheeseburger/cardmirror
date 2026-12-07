// @vitest-environment jsdom
/**
 * `e a <name>` (author search) in Search Everything: the headings in the
 * user's files that answer the author first, then the author's own cards, each
 * group under a heading that opens and closes, the responses labelled
 * "RESPONSE TO <NAME>" with the attack word that matched; then a row that looks
 * the author's cards up on Logos. Headings that only name the author aren't
 * listed. Enter on a block heading inserts the whole block; on a tag, the card.
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const hostState = vi.hoisted(() => ({
  files: [] as Array<{ path: string; relPath: string; mtimeMs: number; size: number }>,
  taglines: {} as Record<string, import('../../src/editor/tagline-search.js').TaglineRecord>,
  bytesByPath: new Map<string, Uint8Array>(),
  inserted: [] as unknown[],
}));

vi.mock('../../src/editor/host/index.js', async (importOriginal) => {
  const mod = await importOriginal<typeof import('../../src/editor/host/index.js')>();
  return {
    ...mod,
    getElectronHost: () => ({
      readFileAtPath: async (p: string) => {
        const bytes = hostState.bytesByPath.get(p);
        if (!bytes) return null;
        return { name: p.split('/').pop()!, bytes, handle: p, format: 'cmir' as const };
      },
    }),
  };
});
vi.mock('../../src/editor/file-search-client.js', async () => {
  const { makeFakeFileIndexClient } = await import('./_fake-file-index.js');
  return {
    getFileIndexClient: async () => makeFakeFileIndexClient(hostState),
    setFileIndexClientForTests: () => {},
  };
});
vi.mock('../../src/editor/speech-doc-send.js', async (importOriginal) => {
  const mod = await importOriginal<typeof import('../../src/editor/speech-doc-send.js')>();
  return {
    ...mod,
    insertSpeechSlice: (_view: unknown, slice: unknown, _atEnd: boolean, after?: () => void) => {
      hostState.inserted.push(slice);
      after?.();
    },
  };
});
vi.mock('../../src/editor/toast.js', () => ({ showToast: vi.fn() }));
vi.mock('../../src/editor/logos-search.js', async (importOriginal) => {
  const mod = await importOriginal<typeof import('../../src/editor/logos-search.js')>();
  return {
    ...mod,
    searchLogos: vi.fn(async () => [
      { id: 'l1', tag: 'Tariffs cause recession', cite: 'Stein 22 (econ prof)', division: 'ndtceda', year: '25', school: 'UTD', side: 'A' },
      { id: 'l2', tag: 'Stein is wrong', cite: 'Park 23', division: 'hspolicy', year: '24', school: 'Lowell', side: 'N' },
    ]),
  };
});

import type { Node as PMNode } from 'prosemirror-model';
import type { EditorView } from 'prosemirror-view';
import { schema, newHeadingId } from '../../src/schema/index.js';
import { serializeNative } from '../../src/native/index.js';
import { extractTaglines } from '../../src/editor/tagline-search.js';
import { DEFAULT_ATTACK_WORDS, parseAttackWords } from '../../src/editor/author-search.js';
import { quickCardSearchUI } from '../../src/editor/quick-card-search-ui.js';
import { settings } from '../../src/editor/settings.js';
import { showToast } from '../../src/editor/toast.js';
import { searchLogos } from '../../src/editor/logos-search.js';

const n = schema.nodes;
const card = (tag: string, cite: string, body: string): PMNode =>
  n['card']!.createChecked(null, [
    n['tag']!.create({ id: newHeadingId() }, schema.text(tag)),
    n['cite_paragraph']!.create(null, schema.text(cite, [schema.marks['cite_mark']!.create()])),
    n['card_body']!.create(null, schema.text(body)),
  ]);
const block = (text: string): PMNode => n['block']!.create({ id: newHeadingId() }, schema.text(text));

function shellDoc(): PMNode {
  return n['doc']!.createChecked(null, [
    block('AT: Stein'),
    card('Stein is a hack: funded by industry', 'Park 20', 'park body words'),
    card('Stein fails on causation', 'Wu 21', 'wu body words'),
    block('Tariffs'),
    card('Tariffs raise prices', 'Stein 21', 'stein body words'),
  ]);
}

const fakeView = { editable: true, focus: () => {}, hasFocus: () => false } as unknown as EditorView;
const input = (): HTMLInputElement => document.querySelector<HTMLInputElement>('.pmd-qcs-input')!;
function type(q: string): void {
  input().value = q;
  input().dispatchEvent(new Event('input', { bubbles: true }));
}
const press = (key: string): void => {
  input().dispatchEvent(new KeyboardEvent('keydown', { key, bubbles: true }));
};
const rows = (): HTMLElement[] => [...document.querySelectorAll<HTMLElement>('.pmd-qcs-row')];
const sections = (): string[] => [...document.querySelectorAll('.pmd-qcs-section')].map((e) => e.textContent ?? '');
const emptyText = (): string => document.querySelector('.pmd-qcs-empty')?.textContent ?? '';
const settle = (): Promise<void> => new Promise((r) => setTimeout(r, 0));
const badge = (row: HTMLElement): string => row.querySelector('.pmd-qcs-row-badge')?.textContent ?? '';
const names = (): string[] => rows().map((r) => r.querySelector('.pmd-qcs-row-name')?.textContent ?? '');

beforeEach(() => {
  const doc = shellDoc();
  hostState.files = [{ path: '/root/Shell.cmir', relPath: 'Shell.cmir', mtimeMs: 5, size: 1 }];
  hostState.taglines = { '/root/Shell.cmir': extractTaglines(doc) };
  hostState.bytesByPath = new Map([['/root/Shell.cmir', serializeNative(doc)]]);
  hostState.inserted = [];
  settings.set('fileSearchRoots', ['/root']);
  vi.mocked(showToast).mockClear();
  quickCardSearchUI.open({ view: fakeView, runCommand: () => {}, openFilePath: () => {} });
});
afterEach(() => {
  if (quickCardSearchUI.isOpen()) quickCardSearchUI.close();
  document.body.innerHTML = '';
});

describe('e a <name>', () => {
  it('asks for a name before anything is typed', async () => {
    type('e a ');
    await settle();
    expect(emptyText()).toMatch(/Type an author’s last name/);
  });

  it('lists the responses to the author first, then their cards; headings that only name them are left out', async () => {
    type('e a stein');
    await settle();
    await settle();
    expect(sections()).toEqual([]);
    expect(names()).toEqual([
      '▾ Responses to Stein · 2',
      'Stein is a hack: funded by industry', // two attack words: first
      'AT: Stein', // one
      '▾ Cards by Stein · 1',
      'Tariffs raise prices',
      'Search Logos for cards by Stein',
    ]);
    expect(rows().map((x) => badge(x))).toEqual(['', 'RESPONSE TO STEIN', 'RESPONSE TO STEIN', '', 'STEIN', 'LOGOS']);
    // "Stein fails on causation" names Stein with no attack word: not listed.
    expect(names().some((t) => t.includes('causation'))).toBe(false);
    // The bar opens on the first response, not on the heading above it.
    expect(rows()[1]!.classList.contains('pmd-qcs-row-active')).toBe(true);
  });

  it('each group opens and closes like a dropdown', async () => {
    type('e a stein');
    await settle();
    await settle();
    press('ArrowUp'); // the Responses heading
    press('Enter');
    await settle();
    expect(names()).toEqual(['▸ Responses to Stein · 2', '▾ Cards by Stein · 1', 'Tariffs raise prices', 'Search Logos for cards by Stein']);
    expect(rows()[0]!.getAttribute('aria-expanded')).toBe('false');
    press('ArrowDown'); // the Cards heading
    press('Enter');
    await settle();
    expect(names()).toEqual(['▸ Responses to Stein · 2', '▸ Cards by Stein · 1', 'Search Logos for cards by Stein']);
    press('ArrowUp');
    press('Enter');
    await settle();
    expect(names()[1]).toBe('Stein is a hack: funded by industry');
  });

  it("the last row looks the author's cards up on Logos and lists only theirs", async () => {
    type('e a stein');
    await settle();
    await settle();
    for (let i = 0; i < 4; i++) press('ArrowDown'); // from the first response to the last row
    expect(document.querySelector('.pmd-qcs-row-active .pmd-qcs-row-name')?.textContent).toBe('Search Logos for cards by Stein');
    press('Enter');
    await settle();
    await settle();
    expect(vi.mocked(searchLogos)).toHaveBeenCalledWith('stein', expect.anything());
    // "Stein is wrong" (cited Park 23) is about Stein, not by Stein: left out.
    expect(names().slice(-2)).toEqual(['▾ Logos cards by Stein · 1', 'Tariffs cause recession']);
  });

  it('shows the attack words that matched, as chips', async () => {
    type('e a stein');
    await settle();
    await settle();
    const chips = (row: HTMLElement): (string | null)[] =>
      [...row.querySelectorAll('.pmd-qcs-chip-attack')].map((c) => c.textContent);
    expect(chips(rows()[1]!)).toEqual(['hack', 'funded']);
    expect(chips(rows()[2]!)).toEqual(['AT']);
    expect(chips(rows()[4]!)).toEqual([]);
  });

  it('says what each response inserts: the whole block, or the card', async () => {
    type('e a stein');
    await settle();
    await settle();
    const snippet = (row: HTMLElement): string => row.querySelector('.pmd-qcs-row-snippet')?.textContent ?? '';
    expect(snippet(rows()[1]!)).toBe('Tag in Shell · inserts the card');
    expect(snippet(rows()[2]!)).toBe('Block in Shell · inserts the whole block');
  });

  it('narrows to a year', async () => {
    type('e a stein 19');
    await settle();
    await settle();
    expect(rows().map((r) => badge(r))).not.toContain('STEIN'); // no Stein 19 card
    expect(names().some((t) => t.startsWith('▾ Cards by'))).toBe(false);
  });

  it('Enter on a tag response inserts just that card, and keeps the bar open', async () => {
    type('e a stein');
    await settle();
    await settle();
    // The bar opens on the first response, the hack heading.
    press('Enter');
    await settle();
    await settle();
    expect(hostState.inserted).toHaveLength(1);
    const { content } = hostState.inserted[0] as {
      content: { size: number; textBetween(a: number, b: number, s?: string): string };
    };
    const text = content.textBetween(0, content.size, ' ');
    expect(text).toContain('Stein is a hack');
    expect(text).toContain('park body words');
    expect(text).not.toContain('wu body words');
    expect(quickCardSearchUI.isOpen()).toBe(true);
    expect(showToast).toHaveBeenCalledWith('Inserted "Stein is a hack: funded by industry".');
  });

  it('Enter on a block response inserts the whole block, everything under it', async () => {
    type('e a stein');
    await settle();
    await settle();
    press('ArrowDown'); // the AT: Stein block
    press('Enter');
    await settle();
    await settle();
    expect(hostState.inserted).toHaveLength(1);
    const { content } = hostState.inserted[0] as {
      content: { size: number; textBetween(a: number, b: number, s?: string): string };
    };
    const text = content.textBetween(0, content.size, ' ');
    expect(text).toContain('AT: Stein');
    expect(text).toContain('park body words');
    expect(text).toContain('wu body words');
    expect(text).not.toContain('stein body words'); // the next block is not part of it
  });

  it('says how to set it up when no search folder is configured', async () => {
    settings.set('fileSearchRoots', []);
    type('e a stein');
    await settle();
    expect(emptyText()).toMatch(/add a file-search folder/);
  });

  it('says nothing matched when the author is unknown', async () => {
    type('e a nobody');
    await settle();
    await settle();
    expect(names()).toEqual(['Search Logos for cards by Nobody']);
  });
});

describe('the attack-word setting', () => {
  it('defaults to the built-in list: no A2; strike and the forms of agree', () => {
    const words = parseAttackWords(settings.get('authorAttackWords'));
    expect(words).toEqual([...DEFAULT_ATTACK_WORDS]);
    expect(words).not.toContain('A2');
    expect(words).toEqual(expect.arrayContaining(['strike', 'agree', 'agrees', 'agreed', 'agreeing']));
  });
});
