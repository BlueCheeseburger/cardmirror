// @vitest-environment node
// Two people co-flowing through a real relay. Needs one running (see
// relay/README.md): set FLOW_RELAY_URL (e.g. http://127.0.0.1:8410/relay) and
// FLOW_RELAY_TOKEN. Without them these tests are skipped.
import { afterAll, describe, expect, it } from 'vitest';
import { RoomsClient } from '../../src/editor/collab/room-client.js';
import { cloneDoc, newFlowDoc, setCell, setCellText, type FlowDoc } from '../../src/editor/flow/flow-model.js';
import { FlowSession, decodeFlowCode, encodeFlowCode } from '../../src/editor/flow/flow-session.js';

const URL = process.env['FLOW_RELAY_URL'];
const TOKEN = process.env['FLOW_RELAY_TOKEN'];

const client = (): RoomsClient => new RoomsClient({ baseUrl: () => URL!, token: () => TOKEN!, requestTimeoutMs: 5000 });

/** A person: their flow, and the session that keeps it in step. */
class Person {
  doc: FlowDoc;
  session!: FlowSession;
  status = '';
  remote = 0;
  constructor(doc: FlowDoc) {
    this.doc = doc;
  }
  deps() {
    return {
      client: client(),
      getDoc: () => this.doc,
      onRemote: (d: FlowDoc) => {
        this.doc = d;
        this.remote++;
      },
      onStatus: (s: string) => (this.status = s),
      streamOpts: { minBackoffMs: 50, maxBackoffMs: 200 },
      retryMs: 100,
    };
  }
  /** Change the flow, as typing does. */
  edit(fn: (d: FlowDoc) => void): void {
    fn(this.doc);
    this.session.localChanged();
  }
}

const sleep = (ms: number) => new Promise((r) => setTimeout(r, ms));
async function until(check: () => boolean, ms = 8000): Promise<void> {
  const start = Date.now();
  while (!check()) {
    if (Date.now() - start > ms) throw new Error('timed out waiting');
    await sleep(25);
  }
}
const canon = (d: FlowDoc) =>
  JSON.stringify(d.sheets.map((s) => ({ ...s, cells: Object.fromEntries(Object.entries(s.cells).sort(([a], [b]) => a.localeCompare(b))) })));

const sessions: FlowSession[] = [];
afterAll(() => sessions.forEach((s) => s.stop()));

describe('flow share codes', () => {
  it('round trip, and are not document codes', () => {
    const code = encodeFlowCode('ab'.repeat(16), new Uint8Array(32).fill(7));
    expect(decodeFlowCode(code)?.roomId).toBe('ab'.repeat(16));
    expect(decodeFlowCode(code.replace('cmflow1', 'cmshare1'))).toBeNull();
    expect(decodeFlowCode('cmflow1.xyz.abc')).toBeNull();
  });
});

describe.skipIf(!URL || !TOKEN)('co-flowing through the relay', () => {
  it('shares a flow, edits both ways, and settles a same-cell clash the same on both', async () => {
    const seedDoc = newFlowDoc();
    setCellText(seedDoc.sheets[0]!, 0, 0, 'the 1AC');
    const alice = new Person(seedDoc);
    alice.session = await FlowSession.host(alice.deps());
    sessions.push(alice.session);

    const bob = new Person(newFlowDoc());
    const joined = await FlowSession.join({ ...bob.deps(), roomId: alice.session.roomId, keyBytes: decodeFlowCode(alice.session.code)!.keyBytes });
    bob.session = joined.session;
    bob.doc = joined.doc;
    sessions.push(bob.session);
    expect(canon(bob.doc)).toBe(canon(alice.doc));
    await until(() => alice.status === 'live' && bob.status === 'live');

    alice.edit((d) => setCellText(d.sheets[0]!, 1, 1, 'alice: not true'));
    await until(() => bob.doc.sheets[0]!.cells['1:1']?.text === 'alice: not true');
    bob.edit((d) => setCellText(d.sheets[0]!, 2, 2, 'bob: turn'));
    await until(() => alice.doc.sheets[0]!.cells['2:2']?.text === 'bob: turn');

    // The same cell at once: whichever wins, both end with it.
    alice.edit((d) => setCellText(d.sheets[0]!, 5, 3, 'alice'));
    bob.edit((d) => setCellText(d.sheets[0]!, 5, 3, 'bob'));
    await until(() => alice.session.idle && bob.session.idle);
    await until(() => canon(alice.doc) === canon(bob.doc));
    expect(['alice', 'bob']).toContain(alice.doc.sheets[0]!.cells['5:3']!.text);

    // Tabs: rename and a new tab travel too.
    alice.edit((d) => (d.sheets[1]!.name = 'Solvency'));
    bob.edit((d) => d.sheets.push({ ...cloneDoc(newFlowDoc()).sheets[0]!, id: 'sbobs', name: 'Bob tab' }));
    await until(() => canon(alice.doc) === canon(bob.doc));
    expect(alice.doc.sheets.map((s) => s.name)).toEqual(expect.arrayContaining(['Solvency', 'Bob tab']));
  }, 30_000);

  it('a late joiner gets everything that happened, and the code stops working once it is closed', async () => {
    const doc = newFlowDoc();
    const host = new Person(doc);
    host.session = await FlowSession.host(host.deps());
    sessions.push(host.session);
    for (let i = 0; i < 25; i++) host.edit((d) => setCell(d.sheets[i % 3]!, i, i % 7, { text: `line ${i}`, bold: i % 2 === 0 }));
    await until(() => host.session.idle);

    const late = new Person(newFlowDoc());
    const joined = await FlowSession.join({ ...late.deps(), roomId: host.session.roomId, keyBytes: decodeFlowCode(host.session.code)!.keyBytes });
    sessions.push(joined.session);
    expect(canon(joined.doc)).toBe(canon(host.doc));

    late.session = joined.session;
    late.doc = joined.doc;
    await host.session.close();
    await until(() => late.status === 'ended');
    await expect(
      FlowSession.join({ ...late.deps(), roomId: host.session.roomId, keyBytes: decodeFlowCode(host.session.code)!.keyBytes }),
    ).rejects.toBeTruthy();
  }, 30_000);

  it('shows where the other person is', async () => {
    const a = new Person(newFlowDoc());
    let seen: { row: number; col: number }[] = [];
    a.session = await FlowSession.host({ ...a.deps(), onPeers: (p) => (seen = p) });
    sessions.push(a.session);
    const b = new Person(newFlowDoc());
    const joined = await FlowSession.join({ ...b.deps(), roomId: a.session.roomId, keyBytes: decodeFlowCode(a.session.code)!.keyBytes });
    b.session = joined.session;
    sessions.push(b.session);
    await until(() => a.status === 'live' && b.status === 'live');
    const sheet = joined.doc.sheets[0]!.id;
    b.session.setCursor(sheet, 4, 2);
    await until(() => seen.some((p) => p.row === 4 && p.col === 2));
  }, 30_000);

  it('queues changes made while the relay is unreachable and sends them after', async () => {
    const a = new Person(newFlowDoc());
    a.session = await FlowSession.host(a.deps());
    sessions.push(a.session);
    const b = new Person(newFlowDoc());
    const joined = await FlowSession.join({ ...b.deps(), roomId: a.session.roomId, keyBytes: decodeFlowCode(a.session.code)!.keyBytes });
    b.session = joined.session;
    b.doc = joined.doc;
    sessions.push(b.session);
    await until(() => a.status === 'live' && b.status === 'live');
    // Alice's connection fails for a while.
    const real = a.session['client'].postUpdate.bind(a.session['client']);
    let down = true;
    a.session['client'].postUpdate = async (...args: Parameters<typeof real>) => {
      if (down) throw new Error('offline');
      return real(...args);
    };
    a.edit((d) => setCellText(d.sheets[0]!, 8, 0, 'typed while offline'));
    await until(() => a.status === 'offline');
    expect(b.doc.sheets[0]!.cells['8:0']).toBeUndefined();
    down = false;
    await until(() => b.doc.sheets[0]!.cells['8:0']?.text === 'typed while offline');
    expect(a.status).toBe('live');
  }, 30_000);
});
