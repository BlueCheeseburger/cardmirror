// @vitest-environment jsdom
/**
 * Opening a file that is already open, in the three-pane workspace: the
 * "already open" question (Go to it / Open a second view / Cancel) for a
 * copy in this window, in a batch, and in another window. Whole app on a
 * fake disk (see _harness.ts); steps against one running app.
 */
import { beforeAll, describe, expect, it } from 'vitest';
import type { EditorView } from 'prosemirror-view';
import { bootApp, cmirBytes, sampleDoc, type App } from './_harness.js';

const PATH = '/docs/Neg Case.cmir';
const OTHER = '/docs/Other.cmir';
const ELSEWHERE = '/docs/Elsewhere.cmir';
let app: App;
let original: EditorView;

/** What the next Open dialog returns. */
let picks: string[] = [];
/** Paths another window owns. */
const ownedElsewhere = new Set<string>();
/** actOnPathOwner calls: [path, action]. */
const acted: Array<[string, string]> = [];

const pick = (path: string): { name: string; bytes: Uint8Array; handle: string } => ({
  name: path.replace(/^.*\//, ''),
  bytes: app.disk.files.get(path)!,
  handle: path,
});
/** The names on the visible panes' chips. */
const chips = (): string[] =>
  [...document.querySelectorAll<HTMLElement>('.pmd-pane-chip-name')]
    .filter((e) => !(e.closest('.pmd-pane') as HTMLElement | null)?.hidden)
    .map((e) => e.textContent ?? '')
    .filter(Boolean);
const dialogText = (): string => app.dialog()?.textContent ?? '';
const button = (label: string): HTMLButtonElement | undefined =>
  [...(app.dialog()?.querySelectorAll<HTMLButtonElement>('button') ?? [])].find((b) =>
    (b.textContent ?? '').includes(label),
  );
async function open(...paths: string[]): Promise<void> {
  picks = paths;
  app.mod.runRibbon('openFile');
  await app.until(() => app.dialog() !== null, 'a dialog after Open');
}
async function waitClosed(): Promise<void> {
  await app.until(() => app.dialog() === null, 'the dialog to close');
  await app.settle();
}

beforeAll(async () => {
  app = await bootApp({
    settings: { multiDocWorkspace: true },
    open: { path: PATH, doc: sampleDoc('Body text'), docId: 'doc-id-1' },
    files: {
      [OTHER]: cmirBytes(sampleDoc('Other body')),
      [ELSEWHERE]: cmirBytes(sampleDoc('Elsewhere body')),
    },
    api: {
      openFile: async () => (picks.length ? pick(picks[0]!) : null),
      openFiles: async () => picks.map(pick),
      openPathCheck: async (path: string) => ({ takenByOther: ownedElsewhere.has(path) }),
      actOnPathOwner: async (path: string, action: string) => {
        acted.push([path, action]);
        return { delivered: true };
      },
    },
  });
  original = app.view();
}, 60_000);

describe('opening a file that is already open, three-pane (whole app, fake disk)', () => {
  it('asks instead of refusing: Go to it, Open a second view, Cancel', async () => {
    await open(PATH);
    expect(dialogText()).toContain('"Neg Case.cmir" is already open.');
    expect(dialogText()).toContain('the same document, not a copy');
    expect(button('Go to it')).toBeDefined();
    expect(button('Open a second view')?.disabled).toBe(false);
    expect(button('Cancel')).toBeDefined();
    app.clickDialog('Cancel');
    await waitClosed();
    expect(chips()).toEqual(['Neg Case']);
  });

  it('Go to it brings the open copy to the top of its stack and focuses it', async () => {
    // Bury the document under another one in the same pane.
    picks = [OTHER];
    app.mod.runRibbon('openFile');
    await app.until(() => app.dialog() !== null, 'the which-pane prompt');
    app.clickDialog('Slot 1');
    await app.until(() => app.mod.getActiveView() !== original, 'Other on top');
    expect(chips()).toEqual(['Other']);

    await open(PATH);
    app.clickDialog('Go to it');
    await waitClosed();
    expect(app.mod.getActiveView()).toBe(original);
    expect(chips()).toEqual(['Neg Case']);
  });

  it('Enter picks Go to it', async () => {
    await open(PATH);
    app.dialog()!.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await waitClosed();
    expect(app.mod.getActiveView()).toBe(original);
    expect(chips()).toEqual(['Neg Case']);
  });

  it('Open a second view asks which pane, then opens a view named :1 and :2', async () => {
    await open(PATH);
    app.clickDialog('Open a second view');
    await app.until(() => /new view of/.test(dialogText()), 'the which-pane prompt');
    app.clickDialog('Slot 2');
    await app.until(() => app.mod.getActiveView() !== original, 'the new view');
    const second = app.view();
    expect(second.state.doc.eq(original.state.doc)).toBe(true);
    expect(chips()).toEqual(['Neg Case:1', 'Neg Case:2']);
    // One document: typing in the new view shows in the first.
    second.dispatch(second.state.tr.insertText(' both', second.state.doc.content.size - 2));
    expect(original.state.doc.textContent).toContain('both');
  });

  it('several files at once: each one already open gets its own question', async () => {
    const before = app.mod.getActiveView();
    await open(PATH, ELSEWHERE);
    // One slot for the batch first.
    expect(dialogText()).toContain('2 files');
    app.clickDialog('Slot 3');
    await app.until(() => dialogText().includes('already open'), 'the already-open question');
    expect(dialogText()).toContain('"Neg Case.cmir" is already open.');
    app.clickDialog('Cancel');
    // The rest of the batch still opens.
    await app.until(() => chips().includes('Elsewhere'), 'Elsewhere to open');
    expect(app.mod.getActiveView()).not.toBe(before);
  });

  it('a file open in another window: asks here, then main acts on that window', async () => {
    ownedElsewhere.add(OTHER);
    await open(OTHER);
    // This window has Other too (from step 2), but another window's claim
    // is asked about first, as before.
    expect(dialogText()).toContain('"Other.cmir" is already open in another window.');
    app.clickDialog('Go to it');
    await waitClosed();
    expect(acted.at(-1)).toEqual([OTHER, 'focus']);

    await open(OTHER);
    app.clickDialog('Open a second view');
    await waitClosed();
    expect(acted.at(-1)).toEqual([OTHER, 'second-view']);

    const calls = acted.length;
    await open(OTHER);
    app.clickDialog('Cancel');
    await waitClosed();
    expect(acted.length).toBe(calls);
    ownedElsewhere.delete(OTHER);
  });

  it('asked by another window: shows the document, or opens a second view here', async () => {
    app.emit('onPathOwnerAct', { path: ELSEWHERE, action: 'focus' });
    await app.until(() => app.view().state.doc.textContent.includes('Elsewhere body'), 'Elsewhere focused');

    app.emit('onPathOwnerAct', { path: ELSEWHERE, action: 'second-view' });
    await app.until(() => /new view of Elsewhere/.test(dialogText()), 'the which-pane prompt');
    app.clickDialog('Cancel');
    await waitClosed();
  });

  it('the OS opened a file this window has: the question shows here', async () => {
    app.emit('onAlreadyOpenPrompt', { path: PATH });
    await app.until(() => dialogText().includes('already open'), 'the already-open question');
    expect(dialogText()).toContain('"Neg Case.cmir" is already open.');
    app.clickDialog('Go to it');
    await waitClosed();
    expect(app.view().state.doc.textContent).toContain('Body text');
  });
});
