// @vitest-environment jsdom
/**
 * Opening a file that is already open, in a single-pane window: the
 * "already open" question for the window's own document, a copy in
 * another window, and the requests main routes here from other windows.
 * "Open a second view" is New Window: the document moves to the
 * (in-process) document host and a linked window is spawned.
 */
import { beforeAll, describe, expect, it } from 'vitest';
import { bootApp, cmirBytes, sampleDoc, type App } from './_harness.js';
import { schema } from '../../src/schema/index.js';
import { DocHostService, type ServiceReply, type ServiceRequest } from '../../src/editor/doc-host-service.js';
import { setDocHostLineFactoryForTests, type DocHostLine } from '../../src/editor/doc-host-client.js';

const PATH = '/docs/Neg Case.cmir';
const OTHER = '/docs/Other.cmir';
let app: App;
const spawned: Array<Record<string, unknown>> = [];
let picks: string[] = [];
const ownedElsewhere = new Set<string>();
const acted: Array<[string, string]> = [];

// The document host, in-process, with delivery on a later tick (as a port).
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

const pick = (path: string): { name: string; bytes: Uint8Array; handle: string } => ({
  name: path.replace(/^.*\//, ''),
  bytes: app.disk.files.get(path)!,
  handle: path,
});
const dialogText = (): string => app.dialog()?.textContent ?? '';
async function open(path: string): Promise<void> {
  picks = [path];
  app.mod.runRibbon('openFile');
  await app.until(() => app.dialog() !== null, 'a dialog after Open');
}
async function waitClosed(): Promise<void> {
  await app.until(() => app.dialog() === null, 'the dialog to close');
  await app.settle();
}

beforeAll(async () => {
  setDocHostLineFactoryForTests(async () => openLine());
  app = await bootApp({
    open: { path: PATH, doc: sampleDoc('Body text'), docId: 'doc-id-1' },
    files: { [OTHER]: cmirBytes(sampleDoc('Other body')) },
    api: {
      spawnWindow: async (p: Record<string, unknown>) => void spawned.push(p),
      openFile: async () => (picks[0] ? pick(picks[0]) : null),
      openFiles: async () => picks.map(pick),
      openPathCheck: async (path: string) => ({ takenByOther: ownedElsewhere.has(path) }),
      actOnPathOwner: async (path: string, action: string) => {
        acted.push([path, action]);
        return { delivered: true };
      },
    } as never,
  });
}, 60_000);

describe('opening a file that is already open, single-pane (whole app)', () => {
  it('asks instead of refusing; Cancel and Go to it leave things as they are', async () => {
    const v = app.view();
    await open(PATH);
    expect(dialogText()).toContain('"Neg Case.cmir" is already open.');
    app.clickDialog('Cancel');
    await waitClosed();
    await open(PATH);
    app.clickDialog('Go to it');
    await waitClosed();
    expect(app.view()).toBe(v);
    expect(spawned.length).toBe(0);
    expect(service.documentCount).toBe(0);
  });

  it('Open a second view opens a linked window, as New Window does', async () => {
    await open(PATH);
    app.clickDialog('Open a second view');
    // The document reaches the host a tick after the spawn request.
    await app.until(() => spawned.length === 1 && service.documentCount === 1, 'the linked window to be spawned');
    expect(typeof spawned[0]!['linkDoc']).toBe('string');
    expect(spawned[0]!['handle']).toBe(PATH);
    expect(service.documentCount).toBe(1);
  });

  it('a file open in another window: asks here, then main acts on that window', async () => {
    ownedElsewhere.add(OTHER);
    await open(OTHER);
    expect(dialogText()).toContain('"Other.cmir" is already open in another window.');
    app.clickDialog('Open a second view');
    await waitClosed();
    expect(acted.at(-1)).toEqual([OTHER, 'second-view']);
    // Nothing opened here.
    expect(spawned.length).toBe(1);
    ownedElsewhere.delete(OTHER);
  });

  it('asked by another window for a second view: opens another linked window', async () => {
    app.emit('onPathOwnerAct', { path: PATH, action: 'second-view' });
    await app.until(() => spawned.length === 2, 'another linked window');
    expect(spawned[1]!['linkDoc']).toBe(spawned[0]!['linkDoc']);
    // A path this window doesn't have is ignored.
    app.emit('onPathOwnerAct', { path: OTHER, action: 'second-view' });
    await app.settle();
    expect(spawned.length).toBe(2);
  });

  it('the OS opened this window’s file: the question shows here', async () => {
    app.emit('onAlreadyOpenPrompt', { path: PATH });
    await app.until(() => dialogText().includes('already open'), 'the already-open question');
    expect(dialogText()).toContain('"Neg Case.cmir" is already open.');
    app.clickDialog('Go to it');
    await waitClosed();
    expect(spawned.length).toBe(2);
  });
});
