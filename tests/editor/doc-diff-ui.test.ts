// @vitest-environment jsdom
/**
 * "Compare documents" (doc-diff-ui.ts) — the two-step overlay: pick two
 * files, then see the diff. `getHost().openFile()` is mocked so this
 * drives the REAL dialog code without a native file picker, the same
 * way other UI tests here stub the host rather than the browser chrome.
 */

import { describe, it, expect, vi, beforeEach, afterEach } from 'vitest';

const openFileMock = vi.fn();
const openFilesMock = vi.fn();
const spawnWindowMock = vi.fn(() => Promise.resolve());
let multiPicker = false;
/** Desktop: the home screen's Compare opens the Downfile-style window. */
let desktop = false;
vi.mock('../../src/editor/host/index.js', () => ({
  getHost: () =>
    multiPicker
      ? { openFile: openFileMock, openFiles: openFilesMock, spawnWindow: spawnWindowMock }
      : { openFile: openFileMock, spawnWindow: spawnWindowMock },
  getElectronHost: () => (desktop ? {} : null),
}));

import { openDocDiff } from '../../src/editor/doc-diff-ui.js';
import { isTakenOver, currentTakeoverTitle, onTakeoverChange } from '../../src/editor/window-takeover.js';
import { serializeNative } from '../../src/native/index.js';
import { toDocx } from '../../src/export/index.js';
import { schema, newHeadingId } from '../../src/schema/index.js';

const q = <T extends Element>(sel: string): T | null => document.querySelector<T>(sel);
const qa = (sel: string): Element[] => Array.from(document.querySelectorAll(sel));

function cardDoc(tag: string, body: string) {
  return schema.nodes['doc']!.createChecked(null, [
    schema.nodes['card']!.createChecked(null, [
      schema.nodes['tag']!.create({ id: newHeadingId() }, schema.text(tag)),
      schema.nodes['card_body']!.create(null, schema.text(body)),
    ]),
  ]);
}

function cardBytes(tag: string, body: string): Uint8Array {
  return serializeNative(cardDoc(tag, body));
}

/** Poll for the results view instead of a fixed microtask flush: a
 *  `.cmir` parse (`parseNative`) resolves within a couple of
 *  microtasks, but a `.docx` parse (`fromDocxFull`) does real async
 *  zip reads and needs actual event-loop ticks to settle. */
async function waitForResults(): Promise<void> {
  await vi.waitFor(
    () => {
      if (!document.querySelector('.pmd-doc-diff-names')) {
        throw new Error('results view not rendered yet');
      }
    },
    { timeout: 2000, interval: 10 },
  );
}

function pickerButtons(): HTMLButtonElement[] {
  return qa('.pmd-doc-diff-picker-row .pmd-doc-diff-btn') as HTMLButtonElement[];
}

function compareBtn(): HTMLButtonElement {
  return q<HTMLButtonElement>('.pmd-doc-diff-topbar-actions .pmd-doc-diff-btn-primary')!;
}

async function flush(): Promise<void> {
  await Promise.resolve();
  await Promise.resolve();
  await Promise.resolve();
}

beforeEach(() => {
  document.body.innerHTML = '';
  openFileMock.mockReset();
  openFilesMock.mockReset();
  spawnWindowMock.mockClear();
  multiPicker = false;
  desktop = false;
});

afterEach(() => {
  document.body.innerHTML = '';
});

describe('Compare documents — the picker step', () => {
  it('shows two empty picker rows and a disabled Compare button', () => {
    openDocDiff();
    expect(q('.pmd-doc-diff-dialog')).not.toBeNull();
    expect(qa('.pmd-doc-diff-picker-row')).toHaveLength(2);
    expect(compareBtn().disabled).toBe(true);
  });

  it('Compare stays disabled until both files are picked', async () => {
    openFileMock.mockResolvedValueOnce({ name: 'a.cmir', bytes: cardBytes('Tag', 'Body') });
    openDocDiff();
    pickerButtons()[0]!.click();
    await flush();
    expect(q('.pmd-doc-diff-picker-name')?.textContent).toBe('a.cmir');
    expect(compareBtn().disabled).toBe(true);
  });

  it('cancelling a file picker (openFile resolves null) leaves that row empty', async () => {
    openFileMock.mockResolvedValueOnce(null);
    openDocDiff();
    pickerButtons()[0]!.click();
    await flush();
    expect(q('.pmd-doc-diff-picker-name-empty')).not.toBeNull();
  });

  it('a multi-select picker fills both rows from one dialog', async () => {
    multiPicker = true;
    openFilesMock.mockResolvedValueOnce([
      { name: 'a.cmir', bytes: cardBytes('Tag', 'Body') },
      { name: 'b.cmir', bytes: cardBytes('Tag', 'Body 2') },
    ]);
    openDocDiff();
    pickerButtons()[0]!.click();
    await flush();
    expect(qa('.pmd-doc-diff-picker-name').map((e) => e.textContent)).toEqual(['a.cmir', 'b.cmir']);
    expect(compareBtn().disabled).toBe(false);
    expect(openFileMock).not.toHaveBeenCalled();
  });

  it('a multi-select picker returning one file fills only the clicked row', async () => {
    multiPicker = true;
    openFilesMock.mockResolvedValueOnce([{ name: 'only.cmir', bytes: cardBytes('Tag', 'Body') }]);
    openDocDiff();
    pickerButtons()[1]!.click();
    await flush();
    expect(qa('.pmd-doc-diff-picker-name').map((e) => e.textContent)).toEqual(['No file chosen', 'only.cmir']);
  });

  it('shows the folder of each picked file under its name, and the full path on hover', async () => {
    multiPicker = true;
    openFilesMock.mockResolvedValueOnce([
      { name: 'Shell.cmir', bytes: cardBytes('Tag', 'Body'), handle: '/Users/sam/Dropbox/Round 3/Shell.cmir' },
      { name: 'Shell.cmir', bytes: cardBytes('Tag', 'Body 2'), handle: 'C:\\debate\\old\\Shell.cmir' },
    ]);
    openDocDiff();
    pickerButtons()[0]!.click();
    await flush();
    const paths = qa('.pmd-doc-diff-picker-row .pmd-doc-diff-path');
    expect(paths.map((e) => e.textContent)).toEqual(['/Users/sam/Dropbox/Round 3', 'C:\\debate\\old']);
    expect((paths[0] as HTMLElement).title).toBe('/Users/sam/Dropbox/Round 3');
  });

  it('shows no path line for a file that has no path (the web edition)', async () => {
    openFileMock.mockResolvedValueOnce({ name: 'a.cmir', bytes: cardBytes('Tag', 'Body') });
    openDocDiff();
    pickerButtons()[0]!.click();
    await flush();
    expect(qa('.pmd-doc-diff-path')).toHaveLength(0);
  });

  it('Cancel closes the dialog', () => {
    openDocDiff();
    const cancel = qa('.pmd-doc-diff-topbar-actions .pmd-doc-diff-btn').find((b) => b.textContent === 'Cancel');
    (cancel as HTMLButtonElement).click();
    expect(q('.pmd-doc-diff-dialog')).toBeNull();
  });
});

describe('Compare documents — taking over the window', () => {
  it('names the window and blocks opens while open, and gives both back on close', () => {
    // Earlier tests leave dialogs un-closed (they only clear the DOM), so
    // watch for this dialog's own enter and leave rather than the absolute state.
    const changes: boolean[] = [];
    const off = onTakeoverChange(() => changes.push(isTakenOver()));
    try {
      openDocDiff();
      expect(changes).toEqual([true]);
      expect(currentTakeoverTitle()).toBe('Compare documents');
      const cancel = qa('.pmd-doc-diff-topbar-actions .pmd-doc-diff-btn').find((b) => b.textContent === 'Cancel');
      (cancel as HTMLButtonElement).click();
      // Closing hands this dialog's own takeover back (the state afterwards
      // depends on whatever earlier tests left open).
      expect(changes).toHaveLength(2);
    } finally {
      off();
    }
  });
});

describe('Compare documents — the results step', () => {
  async function runCompare(bytesA: Uint8Array, bytesB: Uint8Array, nameA = 'a.cmir', nameB = 'b.cmir'): Promise<void> {
    openFileMock.mockResolvedValueOnce({ name: nameA, bytes: bytesA }).mockResolvedValueOnce({ name: nameB, bytes: bytesB });
    openDocDiff();
    pickerButtons()[0]!.click();
    await flush();
    pickerButtons()[1]!.click();
    await flush();
    compareBtn().click();
    await waitForResults();
  }

  it('renders a diff table with the right add/remove cells for a changed line', async () => {
    await runCompare(cardBytes('Tag', 'Old body'), cardBytes('Tag', 'New body'));
    const rows = qa('.pmd-doc-diff-row');
    // Row 1: "Tag" is equal on both sides. Row 2: body changed, left=remove, right=add.
    expect(rows).toHaveLength(2);
    const [equalRow, changedRow] = rows;
    expect(equalRow!.querySelector('.pmd-doc-diff-cell-left .pmd-doc-diff-text')?.textContent).toBe('Tag');
    expect(equalRow!.querySelector('.pmd-doc-diff-cell-right .pmd-doc-diff-text')?.textContent).toBe('Tag');
    expect(changedRow!.querySelector('.pmd-doc-diff-cell-remove .pmd-doc-diff-text')?.textContent).toBe('Old body');
    expect(changedRow!.querySelector('.pmd-doc-diff-cell-add .pmd-doc-diff-text')?.textContent).toBe('New body');
  });

  it('the results screen lists each file\u2019s full path under the names, remove then add', async () => {
    multiPicker = true;
    openFilesMock.mockResolvedValueOnce([
      { name: 'Shell.cmir', bytes: cardBytes('Tag', 'Old body'), handle: '/a/Old/Shell.cmir' },
      { name: 'Shell.cmir', bytes: cardBytes('Tag', 'New body'), handle: '/a/New/Shell.cmir' },
    ]);
    openDocDiff();
    pickerButtons()[0]!.click();
    await flush();
    compareBtn().click();
    await waitForResults();
    const rows = qa('.pmd-doc-diff-path-row');
    expect(rows.map((r) => r.textContent)).toEqual(['\u2212/a/Old/Shell.cmir', '+/a/New/Shell.cmir']);
    // The outline titles carry the path as a tooltip too.
    expect((q('.pmd-doc-diff-outline-left .pmd-doc-diff-outline-title') as HTMLElement).title).toBe('/a/Old/Shell.cmir');
  });

  it('an edited line marks its changed words: struck through on the left, underlined on the right', async () => {
    await runCompare(cardBytes('Tag', 'The plan causes war by 2030.'), cardBytes('Tag', 'The plan prevents war by 2035.'));
    const changedRow = qa('.pmd-doc-diff-row')[1]!;
    const left = changedRow.querySelector('.pmd-doc-diff-cell-remove .pmd-doc-diff-text')!;
    const right = changedRow.querySelector('.pmd-doc-diff-cell-add .pmd-doc-diff-text')!;
    expect(Array.from(left.querySelectorAll('del.pmd-doc-diff-word')).map((e) => e.textContent)).toEqual(['causes', '2030']);
    expect(Array.from(right.querySelectorAll('ins.pmd-doc-diff-word')).map((e) => e.textContent)).toEqual(['prevents', '2035']);
    expect(left.querySelector('ins')).toBeNull();
    expect(right.querySelector('del')).toBeNull();
    // The whole line still reads in order around the marked words.
    expect(left.textContent).toBe('The plan causes war by 2030.');
    expect(right.textContent).toBe('The plan prevents war by 2035.');
  });

  it('unrelated replaced lines stay whole-line colored, with no word marks', async () => {
    await runCompare(cardBytes('Tag', 'Old body'), cardBytes('Tag', 'Entirely different sentence'));
    expect(qa('.pmd-doc-diff-word')).toHaveLength(0);
  });

  it('shows both filenames and a +/- summary count', async () => {
    await runCompare(cardBytes('Tag', 'Old body'), cardBytes('Tag', 'New body'), 'before.cmir', 'after.cmir');
    const names = q('.pmd-doc-diff-names')!.textContent!;
    expect(names).toContain('before.cmir');
    expect(names).toContain('after.cmir');
    expect(q('.pmd-doc-diff-summary-add')?.textContent).toBe('+1');
    expect(q('.pmd-doc-diff-summary-remove')?.textContent).toBe('−1');
  });

  it('identical documents report "No differences."', async () => {
    const bytes = cardBytes('Tag', 'Same body');
    await runCompare(bytes, bytes);
    expect(q('.pmd-doc-diff-summary')?.textContent).toBe('No differences.');
    for (const row of qa('.pmd-doc-diff-row')) {
      expect(row.querySelector('.pmd-doc-diff-cell-remove, .pmd-doc-diff-cell-add')).toBeNull();
    }
  });

  it('"Compare different files" returns to the picker with a fresh pick', () => {
    // Smoke-test the button exists and switches views without asserting
    // internal state — the picker-step tests above cover that view.
    return runCompare(cardBytes('T', 'A'), cardBytes('T', 'B')).then(() => {
      const back = qa('.pmd-doc-diff-topbar-actions .pmd-doc-diff-btn').find((b) => b.textContent === 'Compare different files');
      (back as HTMLButtonElement).click();
      expect(qa('.pmd-doc-diff-picker-row')).toHaveLength(2);
    });
  });

  it('Close closes the dialog', async () => {
    await runCompare(cardBytes('T', 'A'), cardBytes('T', 'B'));
    const close = qa('.pmd-doc-diff-topbar-actions .pmd-doc-diff-btn').find((b) => b.textContent === 'Close');
    (close as HTMLButtonElement).click();
    expect(q('.pmd-doc-diff-dialog')).toBeNull();
  });

  it('reads real .docx bytes too, not just .cmir (fromDocxFull, not parseNative)', async () => {
    const bytesA = await toDocx(cardDoc('Tag', 'Old body'));
    const bytesB = await toDocx(cardDoc('Tag', 'New body'));
    await runCompare(bytesA, bytesB, 'a.docx', 'b.docx');
    const rows = qa('.pmd-doc-diff-row');
    expect(rows).toHaveLength(2);
    const [equalRow, changedRow] = rows;
    expect(equalRow!.querySelector('.pmd-doc-diff-cell-left .pmd-doc-diff-text')?.textContent).toBe('Tag');
    expect(changedRow!.querySelector('.pmd-doc-diff-cell-remove .pmd-doc-diff-text')?.textContent).toBe('Old body');
    expect(changedRow!.querySelector('.pmd-doc-diff-cell-add .pmd-doc-diff-text')?.textContent).toBe('New body');
  });

  it('fills the viewport as a page, not a bounded popup', async () => {
    await runCompare(cardBytes('T', 'A'), cardBytes('T', 'B'));
    const dialog = q<HTMLElement>('.pmd-doc-diff-dialog')!;
    expect(dialog.style.maxWidth).toBe('');
    expect(dialog.classList.contains('pmd-doc-diff-dialog-wide')).toBe(false); // no such class anymore
  });
});

describe('Compare documents — the outline rails', () => {
  // jsdom doesn't implement scrollIntoView; stub it so clicking an
  // outline entry doesn't throw, and so the click can be observed.
  let scrollSpy: ReturnType<typeof vi.fn>;
  beforeEach(() => {
    scrollSpy = vi.fn();
    Element.prototype.scrollIntoView = scrollSpy;
  });

  function multiCardBytes(cards: Array<[tag: string, body: string]>): Uint8Array {
    const doc = schema.nodes['doc']!.createChecked(
      null,
      cards.map(([tag, body]) =>
        schema.nodes['card']!.createChecked(null, [
          schema.nodes['tag']!.create({ id: newHeadingId() }, schema.text(tag)),
          schema.nodes['card_body']!.create(null, schema.text(body)),
        ]),
      ),
    );
    return serializeNative(doc);
  }

  async function runCompare(bytesA: Uint8Array, bytesB: Uint8Array): Promise<void> {
    openFileMock.mockResolvedValueOnce({ name: 'a.cmir', bytes: bytesA }).mockResolvedValueOnce({ name: 'b.cmir', bytes: bytesB });
    openDocDiff();
    pickerButtons()[0]!.click();
    await flush();
    pickerButtons()[1]!.click();
    await flush();
    compareBtn().click();
    await waitForResults();
  }

  /** The real nav panel's rows on one side, and a click on one (the
   *  panel reads pointer events before the click). */
  const navItems = (side: 'left' | 'right'): HTMLElement[] =>
    qa(`.pmd-doc-diff-outline-${side} .pmd-nav-item`) as HTMLElement[];
  /** Row scrolls only — the nav panel scrolls its own items too. */
  const rowScrolls = (): HTMLElement[] =>
    (scrollSpy.mock.contexts as HTMLElement[]).filter((el) => el.classList?.contains('pmd-doc-diff-cell'));
  const navLabel = (el: HTMLElement): string => (el.textContent ?? '').trim();
  function clickNav(el: HTMLElement): void {
    for (const type of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']) {
      el.dispatchEvent(new MouseEvent(type, { bubbles: true, button: 0 }));
    }
  }

  it('shows the real navigation panel with one entry per heading, on both sides', async () => {
    await runCompare(
      multiCardBytes([
        ['First tag', 'body one'],
        ['Second tag', 'body two'],
      ]),
      multiCardBytes([['First tag', 'body one']]),
    );
    expect(qa('.pmd-doc-diff-nav .pmd-nav-panel')).toHaveLength(2);
    expect(qa('.pmd-doc-diff-outline-left .pmd-nav-level-btn').length).toBeGreaterThan(0);
    expect(navItems('left').map(navLabel)).toEqual(['First tag', 'Second tag']);
    expect(navItems('right').map(navLabel)).toEqual(['First tag']);
  });

  it('colours outline entries: red for removed, green for added, none for unchanged', async () => {
    await runCompare(
      multiCardBytes([
        ['Zebra stripes', 'gone entirely'],
        ['Shared tag', 'same body'],
      ]),
      multiCardBytes([
        ['Mango smoothie', 'arrived later'],
        ['Shared tag', 'same body'],
      ]),
    );
    const byLabel = (side: 'left' | 'right', label: string): HTMLElement | undefined =>
      navItems(side).find((el) => navLabel(el).includes(label));
    expect(byLabel('left', 'Zebra stripes')?.dataset['diff']).toBe('remove');
    expect(byLabel('right', 'Mango smoothie')?.dataset['diff']).toBe('add');
    expect(byLabel('left', 'Shared tag')?.dataset['diff']).toBeUndefined();
    expect(byLabel('right', 'Shared tag')?.dataset['diff']).toBeUndefined();
  });

  it('clicking an outline entry scrolls the matching diff row into view', async () => {
    await runCompare(
      multiCardBytes([
        ['First tag', 'body one'],
        ['Second tag', 'body two'],
      ]),
      multiCardBytes([
        ['First tag', 'body one'],
        ['Second tag', 'body two'],
      ]),
    );
    clickNav(navItems('left').find((e) => navLabel(e) === 'Second tag')!);
    expect(rowScrolls()).toHaveLength(1);
    // The scrolled element is the row cell actually holding "Second tag".
    const scrolledEl = rowScrolls()[0]!;
    expect(scrolledEl.textContent).toContain('Second tag');
  });

  it('a heading with no matching diff line (e.g. untitled) is listed and its click is harmless', async () => {
    const untitled = schema.nodes['doc']!.createChecked(null, [
      schema.nodes['card']!.createChecked(null, [
        schema.nodes['tag']!.create({ id: newHeadingId() }), // empty tag text
        schema.nodes['card_body']!.create(null, schema.text('body')),
      ]),
    ]);
    await runCompare(serializeNative(untitled), cardBytes('Tag', 'body'));
    const items = navItems('left');
    expect(items).toHaveLength(1);
    expect(() => clickNav(items[0]!)).not.toThrow();
    expect(rowScrolls()).toHaveLength(0);
  });

  it('two same-named headings on one side jump to their own occurrence, not always the first', async () => {
    await runCompare(
      multiCardBytes([
        ['Extend', 'first occurrence body'],
        ['Extend', 'second occurrence body'],
      ]),
      multiCardBytes([['Extend', 'first occurrence body']]),
    );
    const entries = navItems('left');
    expect(entries).toHaveLength(2);
    clickNav(entries[1]!);
    const scrolledEl = rowScrolls()[0]!;
    // The second "Extend" entry must resolve to the SECOND row with that
    // text (the one belonging to the second card), not the first again.
    const allExtendCells = qa('.pmd-doc-diff-cell-left').filter(
      (e) => e.querySelector('.pmd-doc-diff-text')?.textContent === 'Extend',
    );
    expect(allExtendCells).toHaveLength(2);
    expect(scrolledEl).toBe(allExtendCells[1]);
  });
});

describe('Compare documents — preloaded sides (the disk-conflict dialogs)', () => {
  it('skips the pickers and goes straight to the diff, with a live document on one side', async () => {
    const done = openDocDiff({
      a: { name: 'Aff (on disk)', bytes: cardBytes('Tag', 'old body') },
      b: { name: 'Aff (your version)', doc: cardDoc('Tag', 'new body') },
    });
    await waitForResults();
    expect(qa('.pmd-doc-diff-picker-row')).toHaveLength(0);
    const names = q('.pmd-doc-diff-names')!.textContent ?? '';
    expect(names).toContain('Aff (on disk)');
    expect(names).toContain('Aff (your version)');
    expect(qa('.pmd-doc-diff-cell-left').length).toBeGreaterThan(0);
    // The result promise settles when the dialog is closed.
    let settled = false;
    void done.then(() => (settled = true));
    await flush();
    expect(settled).toBe(false);
    document.dispatchEvent(new KeyboardEvent('keydown', { key: 'Escape', bubbles: true }));
    await vi.waitFor(() => expect(settled).toBe(true), { timeout: 1000 });
    expect(q('.pmd-doc-diff-dialog')).toBeNull();
  });

  it('with only one side given it still shows the picker', () => {
    void openDocDiff({ a: { name: 'Only', doc: cardDoc('T', 'b') } });
    expect(qa('.pmd-doc-diff-picker-row')).toHaveLength(2);
  });
});

describe('Compare documents — the outlines move as one', () => {
  beforeEach(() => {
    Element.prototype.scrollIntoView = vi.fn();
  });

  /** Two sections, each pocket > hat > a card, so there is something to fold. */
  function sectionsDoc(extraTop = false) {
    const N = schema.nodes;
    const kids = [];
    if (extraTop) {
      kids.push(N['pocket']!.create({ id: newHeadingId() }, schema.text('Only in the copy')));
    }
    for (const name of ['Alpha', 'Beta', 'Gamma']) {
      kids.push(N['pocket']!.create({ id: newHeadingId() }, schema.text(name)));
      kids.push(N['hat']!.create({ id: newHeadingId() }, schema.text(`${name} hat`)));
      kids.push(
        N['card']!.createChecked(null, [
          N['tag']!.create({ id: newHeadingId() }, schema.text(`${name} tag`)),
          N['card_body']!.create(null, schema.text(`${name} body`)),
        ]),
      );
    }
    return N['doc']!.createChecked(null, kids);
  }

  async function open(extraTop = false): Promise<void> {
    void openDocDiff({
      a: { name: 'one.cmir', doc: sectionsDoc() },
      b: { name: 'two.cmir', doc: sectionsDoc(extraTop) },
    });
    await waitForResults();
  }
  const items = (side: 'left' | 'right'): HTMLElement[] =>
    qa(`.pmd-doc-diff-outline-${side} .pmd-nav-item`) as HTMLElement[];
  const labels = (side: 'left' | 'right'): string[] => items(side).map((el) => (el.textContent ?? '').trim());
  function press(el: Element): void {
    for (const type of ['pointerdown', 'mousedown', 'pointerup', 'mouseup', 'click']) {
      el.dispatchEvent(new MouseEvent(type, { bubbles: true, button: 0 }));
    }
  }
  const chevronOf = (side: 'left' | 'right', label: string): HTMLElement => {
    const li = items(side).find((el) => (el.textContent ?? '').trim() === label)!;
    return li.querySelector('.pmd-nav-chevron-active') as HTMLElement;
  };

  it('folding a heading in one outline folds the matching heading in the other', async () => {
    await open();
    // Open everything, then fold "Beta" on the LEFT only.
    press(qa('.pmd-doc-diff-outline-left .pmd-nav-level-btn')[3]!);
    expect(labels('left')).toContain('Beta tag');
    expect(labels('right')).toContain('Beta tag');
    chevronOf('left', 'Beta').dispatchEvent(new MouseEvent('click', { bubbles: true }));
    expect(labels('left')).not.toContain('Beta hat');
    expect(labels('right')).not.toContain('Beta hat');
    // The other sections are untouched on both sides, and it unfolds together too.
    expect(labels('right')).toContain('Alpha hat');
    chevronOf('right', 'Beta').dispatchEvent(new MouseEvent('click', { bubbles: true }));
    expect(labels('left')).toContain('Beta hat');
    expect(labels('right')).toContain('Beta hat');
  });

  it('a depth button on either side sets the depth on both', async () => {
    await open();
    press(qa('.pmd-doc-diff-outline-right .pmd-nav-level-btn')[0]!);
    expect(labels('left')).toEqual(['Alpha', 'Beta', 'Gamma']);
    expect(labels('right')).toEqual(['Alpha', 'Beta', 'Gamma']);
    press(qa('.pmd-doc-diff-outline-left .pmd-nav-level-btn')[3]!);
    expect(labels('left')).toContain('Gamma tag');
    expect(labels('right')).toContain('Gamma tag');
  });

  it('a heading only one side has folds on its own and leaves the other alone', async () => {
    await open(true);
    press(qa('.pmd-doc-diff-outline-left .pmd-nav-level-btn')[3]!);
    const before = labels('left');
    chevronOf('right', 'Alpha').dispatchEvent(new MouseEvent('click', { bubbles: true }));
    expect(labels('left')).not.toContain('Alpha hat');
    expect(labels('right')).not.toContain('Alpha hat');
    expect(labels('left').length).toBeLessThan(before.length);
  });

  it('lights the heading at the reading line, on both sides, as the table scrolls', async () => {
    await open(true);
    press(qa('.pmd-doc-diff-outline-left .pmd-nav-level-btn')[3]!);
    const table = q<HTMLElement>('.pmd-doc-diff-table')!;
    const rows = Array.from(table.children) as HTMLElement[];
    // Fake a layout: 40px rows in a 400px window.
    let scrollTop = 0;
    Object.defineProperty(table, 'scrollTop', { get: () => scrollTop, set: (v: number) => (scrollTop = v), configurable: true });
    const rect = (top: number, height: number) =>
      ({ top, bottom: top + height, left: 0, right: 600, width: 600, height, x: 0, y: top, toJSON: () => ({}) }) as DOMRect;
    const spy = vi.spyOn(Element.prototype, 'getBoundingClientRect').mockImplementation(function (this: Element) {
      if (this === table) return rect(0, 400);
      const i = rows.indexOf(this as HTMLElement);
      if (i >= 0) return rect(i * 40 - scrollTop, 40);
      return rect(0, 0);
    });
    const lit = (side: 'left' | 'right'): string =>
      (q(`.pmd-doc-diff-outline-${side} .pmd-nav-item-selected`)?.textContent ?? '').trim();
    const scrollTo = async (y: number): Promise<void> => {
      scrollTop = y;
      table.dispatchEvent(new Event('scroll'));
      await new Promise((r) => setTimeout(r, 60));
    };
    const rowOf = (text: string): number =>
      rows.findIndex((r) => (r.querySelector('.pmd-doc-diff-cell-left .pmd-doc-diff-text')?.textContent ?? '') === text);
    try {
      // The reading line is a third of the way down once scrolled that far.
      await scrollTo(rowOf('Beta tag') * 40 - 400 / 3 + 5);
      expect(lit('left')).toBe('Beta tag');
      expect(lit('right')).toBe('Beta tag');
      await scrollTo(rowOf('Gamma hat') * 40 - 400 / 3 + 5);
      expect(lit('left')).toBe('Gamma hat');
      expect(lit('right')).toBe('Gamma hat');
    } finally {
      spy.mockRestore();
    }
  });
});

describe('Compare documents — the desktop window (fork, 2026-12-17)', () => {
  it('two files on disk open in a window of their own: the first read-only, a copy of the second for the merges', async () => {
    desktop = true;
    const bytesB = cardBytes('Tag', 'New body');
    openFileMock
      .mockResolvedValueOnce({ name: 'Old.cmir', bytes: cardBytes('Tag', 'Old body'), handle: '/a/Old.cmir' })
      .mockResolvedValueOnce({ name: 'New.cmir', bytes: bytesB, handle: '/a/New.cmir' });
    const done = openDocDiff();
    pickerButtons()[0]!.click();
    await flush();
    pickerButtons()[1]!.click();
    await flush();
    compareBtn().click();
    await done;
    expect(spawnWindowMock).toHaveBeenCalledTimes(1);
    expect(spawnWindowMock).toHaveBeenCalledWith({
      filename: 'New (merged).cmir',
      bytes: bytesB,
      handle: null,
      format: 'cmir',
      uid: null,
      downfile: { fromPath: '/a/Old.cmir', fromName: 'Old.cmir', compare: true },
    });
    expect(q('.pmd-doc-diff-overlay')).toBeNull();
  });

  it('a side with no file on disk compares in the dialog as before', async () => {
    desktop = true;
    openFileMock
      .mockResolvedValueOnce({ name: 'a.cmir', bytes: cardBytes('T', 'A') })
      .mockResolvedValueOnce({ name: 'b.cmir', bytes: cardBytes('T', 'B') });
    openDocDiff();
    pickerButtons()[0]!.click();
    await flush();
    pickerButtons()[1]!.click();
    await flush();
    compareBtn().click();
    await waitForResults();
    expect(spawnWindowMock).not.toHaveBeenCalled();
  });
});
