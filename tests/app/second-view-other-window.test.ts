// @vitest-environment jsdom
/**
 * A second view in ANOTHER window, from the three-pane workspace: New
 * Window asks which window (main's chooser), then the document moves to
 * the document host and the chosen window gets a pane that follows it.
 * One running app is window A; the host service runs in-process; window
 * B is a bare follower (the same RemoteDocView a real pane uses), so both
 * ends of every exchange are real code. A pane JOINING a document another
 * window has is tested on this same app: it is sent its own document,
 * the way main hands a window a linked view.
 */
import { beforeAll, describe, expect, it } from 'vitest';
import { EditorState } from 'prosemirror-state';
import type { EditorView } from 'prosemirror-view';
import { bootApp, sampleDoc, type App } from './_harness.js';
import { schema } from '../../src/schema/index.js';
import { DocHostService, type ServiceReply, type ServiceRequest } from '../../src/editor/doc-host-service.js';
import { setDocHostLineFactoryForTests, type DocHostLine } from '../../src/editor/doc-host-client.js';
import { RemoteDocView, remoteViewState } from '../../src/editor/remote-doc.js';
import { commentsPlugin } from '../../src/editor/comments-plugin.js';

const PATH = '/docs/File.cmir';
let app: App;
let v1: EditorView;

// What main's window chooser answers next, and what the app sent where.
let nextWindowChoice: unknown = { kind: 'window', id: 7 };
const sentViews: Array<{ id: number; payload: Record<string, unknown> }> = [];
const spawned: Array<Record<string, unknown>> = [];
const chooserAsks: Array<{ name: string; asker: number | undefined }> = [];

const handlers = new Map<string, (r: ServiceReply) => void>();
const service = new DocHostService(schema, (view, reply) => {
  const copy = JSON.parse(JSON.stringify(reply)) as ServiceReply;
  setTimeout(() => handlers.get(view)?.(copy), 0);
});
let lines = 0;
function openLine(): DocHostLine {
  const view = `line-${++lines}`;
  return {
    view,
    send: (req) => {
      const copy = JSON.parse(JSON.stringify(req)) as ServiceRequest;
      setTimeout(() => service.handle(view, copy), 0);
    },
    onReply: (h) => void handlers.set(view, h),
    close: () => {
      handlers.delete(view);
      setTimeout(() => service.viewGone(view), 0);
    },
  };
}

/** Window B: a state following the document. */
class Follower {
  state!: EditorState;
  link!: RemoteDocView;
  views: string[] = [];
  notes: unknown[] = [];
  line = openLine();
  constructor(readonly doc: string) {
    this.line.onReply((r) => {
      if (r.t === 'attached') {
        this.state = remoteViewState(schema, r.snapshot, [commentsPlugin]);
        // eslint-disable-next-line @typescript-eslint/no-this-alias
        const self = this;
        this.link = new RemoteDocView({
          id: this.line.view,
          editor: { get state() { return self.state; }, apply: (tr) => { self.state = self.state.apply(tr); } },
          send: (msg) => this.line.send({ t: 'doc', doc, msg }),
          version: r.snapshot.seq,
        });
        this.link.adoptSnapshot(r.snapshot);
      } else if (r.t === 'doc') this.link.receive(r.msg);
      else if (r.t === 'views') this.views = r.views;
      else if (r.t === 'note') this.notes.push(r.note);
    });
    this.line.send({ t: 'attach', doc });
  }
  type(text: string): void {
    this.link.dispatch(this.state.tr.insertText(text, this.state.doc.content.size - 2));
  }
  note(note: unknown): void {
    this.line.send({ t: 'note', doc: this.doc, note });
  }
  leave(): void {
    this.line.send({ t: 'detach', doc: this.doc });
    this.line.close();
  }
}

const text = (v: EditorView): string => v.state.doc.textContent;
const chips = (): string[] =>
  [...document.querySelectorAll<HTMLElement>('.pmd-pane-chip-name')]
    .filter((e) => !(e.closest('.pmd-pane') as HTMLElement | null)?.hidden)
    .map((e) => e.textContent ?? '')
    .filter(Boolean);
function typeIn(v: EditorView, t: string): void {
  v.dispatch(v.state.tr.insertText(t, v.state.doc.content.size - 2));
}
/** Click the ✕ on the chip of `v`'s pane. */
function closePane(v: EditorView): void {
  v.dom.closest('.pmd-pane')!.querySelector<HTMLElement>('.pmd-pane-chip-close')!.click();
}
const pause = (): Promise<void> => new Promise((r) => setTimeout(r, 600));
const saved = (f: Follower): Array<{ version: number; handle: string | null }> =>
  f.notes.filter((n) => (n as { t: string }).t === 'saved') as never;

beforeAll(async () => {
  setDocHostLineFactoryForTests(async () => openLine());
  // This file's imports load the settings store before bootApp writes its
  // settings: set three-pane on the store itself.
  const { settings } = await import('../../src/editor/settings.js');
  settings.set('multiDocWorkspace', true);
  // The one-time home-screen tips question would sit over the app.
  settings.set('hasSeenTipsOffer', true);
  app = await bootApp({
    settings: { multiDocWorkspace: true },
    open: { path: PATH, doc: sampleDoc('Body text'), docId: 'doc-id-1' },
    api: {
      pickViewWindow: async (name: string, asker?: number) => {
        chooserAsks.push({ name, asker });
        return nextWindowChoice;
      },
      sendLinkedView: async (id: number, payload: Record<string, unknown>) => {
        sentViews.push({ id, payload });
        return { delivered: true };
      },
      spawnWindow: async (p: Record<string, unknown>) => void spawned.push(p),
    } as never,
  });
  v1 = app.view();
}, 60_000);

let b: Follower;

describe('A second view in another window, from three-pane (whole app, in-process document host)', { timeout: 20_000 }, () => {
  it('New Window asks which window, then hands the document to the window picked', async () => {
    app.type(' ONE');
    await pause();
    app.mod.runRibbon('newWindow');
    // The document reaches the host on a later tick than the send (the
    // in-process line delivers on a timer): wait for both.
    await app.until(() => sentViews.length === 1 && service.documentCount === 1, 'the view to be sent to the other window');
    expect(chooserAsks.at(-1)).toEqual({ name: 'File.cmir', asker: undefined });
    const { id, payload } = sentViews[0]!;
    expect(id).toBe(7);
    expect(payload['handle']).toBe(PATH);
    expect(payload['filename']).toBe('File.cmir');
    expect(payload['docId']).toBe('doc-id-1');
    expect(payload['markDirty']).toBe(true);
    expect(typeof payload['linkDoc']).toBe('string');
    expect(service.documentCount).toBe(1);
    // No pane picker here: the view goes to the other window.
    expect(app.dialog()).toBeNull();
    b = new Follower(payload['linkDoc'] as string);
    await app.until(() => chips().includes('File:1'), 'this pane to be numbered');
    expect(b.state.doc.textContent).toBe(text(v1));
  });

  it('edits made in either window show in both', async () => {
    typeIn(v1, ' A');
    b.type(' B');
    await app.until(() => text(v1).includes(' A') && text(v1).includes(' B') && b.state.doc.eq(v1.state.doc), 'both windows to agree');
  });

  it('this pane keeps the file work: Save writes the file and the other window hears', async () => {
    app.mod.runRibbon('save');
    await app.until(() => app.textOnDisk(PATH).includes(' B'), 'the save to land');
    await app.until(() => saved(b).length > 0, 'the saved note');
    expect(saved(b).at(-1)!.handle).toBe(PATH);
  });

  it('a save asked for in the other window is done here', async () => {
    b.type(' MORE');
    await app.until(() => text(v1).includes('MORE'), 'the edit to arrive');
    const before = saved(b).length;
    b.note({ t: 'please-save' });
    await app.until(() => app.textOnDisk(PATH).includes('MORE'), 'the delegated save to land');
    await app.until(() => saved(b).length > before, 'the saved note');
  });

  it('a further view in THIS window follows the document host too', async () => {
    nextWindowChoice = { kind: 'this' };
    app.mod.runRibbon('newWindow');
    await app.until(() => app.dialog() !== null, 'the which-pane prompt');
    app.clickDialog('Slot 2');
    await app.until(() => app.mod.getActiveView() !== v1, 'the new pane');
    const v2 = app.view();
    // Window B is view 2.
    await app.until(() => chips().includes('File:3'), 'three views numbered');
    expect(chips()).toEqual(['File:1', 'File:3']);
    expect(text(v2)).toBe(text(v1));
    typeIn(v2, ' TWO');
    await app.until(() => text(v1).includes('TWO') && b.state.doc.textContent.includes('TWO'), 'everyone to follow');

    // That pane does no file work: its Save asks the first pane, and it
    // comes back clean when the save lands.
    const writes = app.disk.writes.get(PATH) ?? 0;
    app.mod.runRibbon('save');
    await app.until(() => (app.disk.writes.get(PATH) ?? 0) > writes, 'the save to land');
    expect(app.textOnDisk(PATH)).toContain('TWO');

    // Closing it asks nothing (the document stays open elsewhere).
    typeIn(v2, ' X');
    await app.until(() => b.state.doc.textContent.includes(' X'), 'the edit to reach the document');
    closePane(v2);
    await app.until(() => !chips().includes('File:3'), 'the pane to close');
    expect(app.dialog()).toBeNull();
    nextWindowChoice = { kind: 'window', id: 7 };
  });

  it('"New window" in the chooser opens a window that follows the document', async () => {
    nextWindowChoice = { kind: 'new-window' };
    (v1.dom.closest('.pmd-pane') as HTMLElement).dispatchEvent(new MouseEvent('mousedown'));
    app.mod.runRibbon('newWindow');
    await app.until(() => spawned.length === 1, 'the window to be spawned');
    expect(spawned[0]!['linkDoc']).toBe(b.doc);
    expect(spawned[0]!['handle']).toBe(PATH);
    expect((spawned[0]!['bytes'] as Uint8Array).length).toBe(0);
    nextWindowChoice = { kind: 'window', id: 7 };
  });

  it('a window sent a view of a document asks which pane, then follows it', async () => {
    app.emit('onLinkedView', {
      linkDoc: b.doc,
      filename: 'File.cmir',
      handle: PATH,
      format: 'cmir',
      docId: 'doc-id-1',
      markDirty: false,
    });
    await app.until(() => app.dialog() !== null, 'the which-pane prompt');
    app.clickDialog('Slot 3');
    await app.until(() => app.mod.getActiveView() !== v1, 'the joined pane');
    const v3 = app.view();
    expect(text(v3)).toBe(text(v1));
    // It claimed no path: the first pane does the file work.
    typeIn(v3, ' THREE');
    await app.until(() => text(v1).includes('THREE') && b.state.doc.textContent.includes('THREE'), 'everyone to follow');
    closePane(v3);
    await app.until(() => !v3.dom.isConnected, 'the joined pane to close');
    expect(app.dialog()).toBeNull();
  });

  it('asked for a second view from another window, it tells the chooser which window asked', async () => {
    const before = sentViews.length;
    app.emit('onPathOwnerAct', { path: PATH, action: 'second-view', asker: 9 });
    await app.until(() => sentViews.length === before + 1, 'the view to be sent');
    expect(chooserAsks.at(-1)).toEqual({ name: 'File.cmir', asker: 9 });
    expect(sentViews.at(-1)!.payload['linkDoc']).toBe(b.doc);
  });

  let v4: EditorView;
  it('when the pane doing the file work closes, the next window takes it over; nothing is asked', async () => {
    // Another pane of it here first (view 3), so this window keeps one.
    nextWindowChoice = { kind: 'this' };
    (v1.dom.closest('.pmd-pane') as HTMLElement).dispatchEvent(new MouseEvent('mousedown'));
    app.mod.runRibbon('newWindow');
    await app.until(() => app.dialog() !== null, 'the which-pane prompt');
    app.clickDialog('Slot 2');
    await app.until(() => app.mod.getActiveView() !== v1, 'the new pane');
    v4 = app.view();
    await app.until(() => chips().length === 2, 'both panes named');

    typeIn(v1, ' UNSAVED');
    await app.until(() => b.state.doc.textContent.includes('UNSAVED'), 'the edit to reach the document');
    closePane(v1);
    await app.until(() => b.views.length === 2 && !v1.dom.isConnected, 'the first pane to leave');
    expect(app.dialog()).toBeNull();
    expect(service.hostOf(b.doc)!.state.doc.textContent).toContain('UNSAVED');
    // Window B is first now: it does the file work, and this pane is :2.
    expect(b.views[0]).toBe(b.line.view);
    await app.until(() => chips().includes('File:2'), 'this pane renumbered');
  });

  it('closing this window while another shows the document asks nothing, even with unsaved changes', async () => {
    typeIn(v4, ' LAST');
    await app.until(() => b.state.doc.textContent.includes('LAST'), 'the edit to reach the document');
    const closes = app.called('closeSelf');
    app.emit('onCloseRequest');
    await app.until(() => app.called('closeSelf') === closes + 1, 'the window to close');
    expect(app.dialog()).toBeNull();
    await app.until(() => b.views.length === 1, 'the other window to be the only view');
    expect(service.hostOf(b.doc)!.state.doc.textContent).toContain('LAST');
  });
});
