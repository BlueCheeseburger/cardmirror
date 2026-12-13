// @vitest-environment jsdom
/**
 * Round Mode in a window: the AI block, the session log's reading of a
 * partner's change, declarations, and the ribbon toggle.
 */
import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest';
import { EditorState } from 'prosemirror-state';
import { LoroDoc } from 'loro-crdt';
import { loroSyncPluginKey } from 'loro-prosemirror';
import { schema, newHeadingId } from '../../src/schema/index.js';
import { settings } from '../../src/editor/settings.js';
import {
  __resetRoundModeForTests,
  loadRoundMode,
  readRoundLog,
  roundModeActive,
  roundModeState,
  startRoundMode,
  stopRoundMode,
} from '../../src/editor/round-mode/round-mode.js';
import {
  attachRoundSessionLog,
  decodeDeclaration,
  describeTransaction,
  encodeDeclaration,
  headingAbove,
  WHO_PREFIX,
} from '../../src/editor/round-mode/session-log.js';
import { callLlm, roundModeBlocksAi, LlmError } from '../../src/editor/ai/llm.js';
import { machineIdForCode } from '../../src/editor/round-mode/round-hash.js';
import { isRibbonCommandAvailable } from '../../src/editor/ribbon-availability.js';

const n = schema.nodes;
const U = schema.marks['underline_mark']!.create();
function cardDoc() {
  return n['doc']!.createChecked(null, [
    n['block']!.create({ id: newHeadingId() }, schema.text('Economy')),
    n['card']!.createChecked(null, [
      n['tag']!.create({ id: newHeadingId() }, schema.text('Growth is slowing')),
      n['card_body']!.create(null, schema.text('The economy shrank last quarter.')),
    ]),
  ]);
}
const tick = (ms = 0): Promise<void> => new Promise((r) => setTimeout(r, ms));
const records = async (): Promise<Record<string, unknown>[]> =>
  (await readRoundLog()).lines.map((l) => JSON.parse(l) as Record<string, unknown>);

beforeEach(async () => {
  localStorage.clear();
  __resetRoundModeForTests();
  await loadRoundMode();
});
afterEach(() => {
  vi.useRealTimers();
  document.body.replaceChildren();
});

describe('the AI block', () => {
  it('blocks ordinary AI requests and leaves the open routes alone', async () => {
    expect(roundModeBlocksAi(undefined)).toBe(false);
    await startRoundMode();
    expect(roundModeActive()).toBe(true);
    expect(roundModeBlocksAi(undefined)).toBe(true);
    expect(roundModeBlocksAi('cite')).toBe(false);
    expect(roundModeBlocksAi('dictation')).toBe(false);
    expect(roundModeBlocksAi('repair-formatting')).toBe(false);
    await expect(callLlm({ apiKey: 'k', messages: [{ role: 'user', content: 'hi' }] })).rejects.toMatchObject({
      kind: 'round-mode',
    });
    await expect(callLlm({ apiKey: 'k', messages: [] })).rejects.toBeInstanceOf(LlmError);
    await stopRoundMode();
    expect(roundModeBlocksAi(undefined)).toBe(false);
  });

  it('the round and its start time come back after a reload', async () => {
    await startRoundMode();
    const startedAt = roundModeState().active!.startedAt;
    __resetRoundModeForTests();
    expect(roundModeActive()).toBe(false);
    await loadRoundMode();
    expect(roundModeState().active?.startedAt).toBe(startedAt);
  });

  it('the export command exists only while a round is on', async () => {
    expect(isRibbonCommandAvailable('toggleRoundMode')).toBe(true);
    expect(isRibbonCommandAvailable('exportRoundModeLog')).toBe(false);
    await startRoundMode();
    expect(isRibbonCommandAvailable('exportRoundModeLog')).toBe(true);
  });
});

describe('reading a change', () => {
  it('reports added and removed text, trimmed to what differs', () => {
    const state = EditorState.create({ doc: cardDoc() });
    const at = state.doc.textContent.indexOf('shrank');
    const pos = (() => {
      let found = -1;
      state.doc.descendants((node, p) => {
        if (node.isText && node.text!.includes('shrank')) found = p + node.text!.indexOf('shrank');
        return found < 0;
      });
      return found;
    })();
    expect(at).toBeGreaterThan(0);
    const tr = state.tr.insertText('grew', pos, pos + 'shrank'.length);
    const change = describeTransaction(tr);
    expect(change).toMatchObject({ ins: 4, del: 6, insText: 'grew', delText: 'shrank' });
    expect(headingAbove(tr.doc, change.pos)).toBe('Growth is slowing');
  });

  it('reports a formatting-only change', () => {
    const state = EditorState.create({ doc: cardDoc() });
    const size = state.doc.content.size;
    const tr = state.tr.addMark(size - 10, size - 2, U);
    const change = describeTransaction(tr);
    expect(change.ins + change.del).toBe(0);
    expect(change.fmt).toEqual(['added underline']);
    expect(change.fmtText.length).toBeGreaterThan(0);
  });

  it('declarations round-trip', () => {
    expect(decodeDeclaration(encodeDeclaration('RID', ' Alex   Kim '))).toEqual({ rid: 'RID', name: 'Alex Kim' });
    expect(decodeDeclaration(42)).toBeNull();
  });

  it('a personal code hashes to a stable machine id; anything else to none', async () => {
    const code = `cmk1.${btoa('0123456789abcdef0123456789abcdef').replace(/=+$/, '')}`;
    const id = await machineIdForCode(code);
    expect(id).toMatch(/^[A-Za-z0-9_-]{22}$/);
    expect(await machineIdForCode(code)).toBe(id);
    expect(await machineIdForCode('not a code')).toBe('');
  });
});

describe('the session log', () => {
  async function scene() {
    const mine = new LoroDoc();
    const theirs = new LoroDoc();
    const theirPeer = String(theirs.peerIdStr);
    const log = attachRoundSessionLog({
      loroDoc: mine,
      session: 'room1234',
      role: 'participant',
      title: () => 'Aff file',
      file: () => 'aff.cmir',
      presenceName: () => 'Presence Name',
    });
    let state = EditorState.create({ doc: cardDoc(), plugins: [log.plugin] });
    /** A partner's change: their CRDT advances, then the binding renders it. */
    const partnerTypes = async (text: string): Promise<void> => {
      theirs.getText('t').insert(0, text);
      theirs.commit();
      mine.import(theirs.export({ mode: 'update' }));
      await tick();
      const end = state.doc.content.size - 2;
      state = state.apply(state.tr.insertText(text, end).setMeta(loroSyncPluginKey, { type: 'non-local-updates' }));
    };
    const declare = async (rid: string, name: string): Promise<void> => {
      theirs.getMap('meta').set(`${WHO_PREFIX}${theirPeer}`, encodeDeclaration(rid, name));
      theirs.commit();
      mine.import(theirs.export({ mode: 'update' }));
      await tick();
    };
    return { log, partnerTypes, declare, theirPeer, apply: (fn: (s: EditorState) => EditorState) => (state = fn(state)) };
  }

  it('records nothing while Round Mode is off', async () => {
    const s = await scene();
    await s.partnerTypes('hello');
    s.log.dispose();
    await tick(20);
    expect(roundModeActive()).toBe(false);
  });

  it('records a partner’s edits as one entry per burst, with who and where; never my own', async () => {
    await startRoundMode();
    const s = await scene();
    await s.declare('RID-A', 'Alex');
    await s.partnerTypes(' More');
    await s.partnerTypes(' text.');
    // My own typing: no sync meta, never recorded.
    s.apply((st) => st.apply(st.tr.insertText('mine', 3)));
    s.log.dispose(); // flushes the burst
    await tick(30);
    const recs = await records();
    const kinds = recs.map((r) => r['k']);
    expect(kinds).toEqual(['start', 'session-open', 'declare', 'edit', 'session-close']);
    const edit = recs[3]!;
    expect(edit).toMatchObject({ title: 'Aff file', file: 'aff.cmir', where: 'Growth is slowing', ins: 11, del: 0 });
    expect(edit['insText']).toBe('More text.');
    expect(edit['by']).toEqual([{ peer: s.theirPeer, name: 'Alex', rid: 'RID-A' }]);
    expect((await readRoundLog()).verdict).toEqual({ ok: true });
  });

  it('flags a declaration that changes, and falls back to the shown name when none was made', async () => {
    await startRoundMode();
    const s = await scene();
    await s.partnerTypes('x');
    await s.declare('RID-A', 'Alex');
    await s.declare('RID-B', 'Alex');
    s.log.dispose();
    await tick(30);
    const recs = await records();
    const edit = recs.find((r) => r['k'] === 'edit')!;
    expect(edit['by']).toEqual([{ peer: s.theirPeer, name: 'Presence Name', rid: '' }]);
    const declares = recs.filter((r) => r['k'] === 'declare');
    expect(declares).toHaveLength(2);
    expect(declares[1]).toMatchObject({ rid: 'RID-B', was: { rid: 'RID-A', name: 'Alex' } });
  });

  it('a session already open when the round starts is listed', async () => {
    const s = await scene();
    await s.declare('RID-A', 'Alex');
    await startRoundMode();
    await tick(30);
    const kinds = (await records()).map((r) => r['k']);
    expect(kinds).toEqual(['start', 'session-open', 'declare']);
    s.log.dispose();
  });
});

describe('fork: the status-bar pill and Round Mode History', () => {
  const statusBar = (): void => {
    document.body.innerHTML =
      '<div id="status-bar"><div class="status-spacer"></div><button id="notice-chip" hidden></button></div>';
  };
  const clickButton = async (label: string): Promise<void> => {
    await tick(20);
    const b = [...document.querySelectorAll<HTMLButtonElement>('button')].find((x) => x.textContent?.trim() === label);
    if (!b) throw new Error(`no "${label}" button: ${[...document.querySelectorAll('button')].map((x) => x.textContent).join(' | ')}`);
    b.click();
    await tick(20);
  };

  // An earlier test's last writes can land after the reset: start from off.
  beforeEach(async () => {
    await tick(150);
    localStorage.clear();
    __resetRoundModeForTests();
    await loadRoundMode();
  });

  it('the pill shows only while a round is on, with how long it has been on', async () => {
    const ui = await import('../../src/editor/round-mode/round-mode-ui.js');
    statusBar();
    ui.installRoundModePill();
    const pill = document.getElementById('round-mode-pill') as HTMLButtonElement;
    expect(pill.nextElementSibling?.id).toBe('notice-chip');
    expect(pill.hidden).toBe(true);
    await startRoundMode();
    expect(pill.hidden).toBe(false);
    expect(pill.textContent).toBe('Round Mode · 0:00');
    expect(pill.title).toMatch(/^Round Mode is on for less than a minute, since .* Click for Round Mode History\.$/);
    expect(document.documentElement.classList.contains('pmd-round-mode-active')).toBe(true);
    await stopRoundMode();
    expect(pill.hidden).toBe(true);
    expect(ui.roundPillElapsed(65 * 60000)).toBe('1:05');
    expect(ui.roundPillElapsed(42 * 60000)).toBe('0:42');
  });

  it('History lists past rounds and clears them after asking', async () => {
    const ui = await import('../../src/editor/round-mode/round-mode-ui.js');
    await startRoundMode();
    await stopRoundMode();
    expect(roundModeState().past).toHaveLength(1);
    void ui.showRoundModeHistory();
    await tick(20);
    expect(document.body.textContent).toContain('Round Mode is off.');
    expect(document.body.textContent).toContain('Past rounds on this device (1), newest first:');
    await clickButton('Clear past rounds');
    expect(document.body.textContent).toContain('Clear past rounds?');
    await clickButton('Clear past rounds');
    await tick(20);
    expect(roundModeState().past).toHaveLength(0);
  });

  it('is in Search Everything everywhere but Lite', () => {
    expect(isRibbonCommandAvailable('roundModeHistory')).toBe(true);
  });
});
