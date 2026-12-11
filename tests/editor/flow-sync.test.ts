// @vitest-environment jsdom
// One flow shared by every window: a change in one window reaches the others
// over a BroadcastChannel, and a new window picks the flow up from
// localStorage.
import { afterAll, beforeAll, describe, expect, it, vi } from 'vitest';
import { newFlowDoc, setCellText, activeSheet } from '../../src/editor/flow/flow-model.js';

const SHARED_KEY = 'pmd-flow-shared';
const CHANNEL = 'pmd-flow-sync';

type Dock = typeof import('../../src/editor/flow/flow-dock.js');
let dock: Dock;
let other: BroadcastChannel;

function memoryStorage(): Storage {
  const m = new Map<string, string>();
  return {
    get length() {
      return m.size;
    },
    key: (i: number) => [...m.keys()][i] ?? null,
    getItem: (k: string) => m.get(k) ?? null,
    setItem: (k: string, v: string) => void m.set(k, String(v)),
    removeItem: (k: string) => void m.delete(k),
    clear: () => m.clear(),
  };
}

function waitFor(check: () => boolean, ms = 1000): Promise<void> {
  const start = Date.now();
  return new Promise((resolve, reject) => {
    const tick = (): void => {
      if (check()) resolve();
      else if (Date.now() - start > ms) reject(new Error('timed out'));
      else setTimeout(tick, 10);
    };
    tick();
  });
}

describe('one flow shared by every window', () => {
  beforeAll(async () => {
    vi.stubGlobal('localStorage', memoryStorage());
    vi.stubGlobal('sessionStorage', memoryStorage());
    vi.stubGlobal(
      'ResizeObserver',
      class {
        observe(): void {}
        disconnect(): void {}
      },
    );
    // A flow another window left in localStorage before this one opened.
    const saved = newFlowDoc('advantage');
    setCellText(activeSheet(saved), 0, 0, 'From the other window');
    localStorage.setItem(
      SHARED_KEY,
      JSON.stringify({ doc: saved, fileName: 'Round 1.xlsx', handle: null, dirty: true, autosave: true, foreign: false, claimer: null }),
    );
    document.body.innerHTML = '<div id="ribbon"><div id="formatting-panel"></div></div><div id="status-bar"></div>';
    dock = await import('../../src/editor/flow/flow-dock.js');
    dock.installFlowDock({
      extract: () => ({ ok: false, error: 'no-active-doc' }) as never,
      jump: async () => ({ ok: false }) as never,
      getSpeechUid: () => null,
      clearDocSpeech: () => {},
      onSpeechChange: () => {},
      confirmClose: async () => 'discard',
      refreshZoom: () => {},
    });
    other = new BroadcastChannel(CHANNEL);
  });

  afterAll(() => {
    other?.close();
    vi.unstubAllGlobals();
  });

  it('a new window shows the shared flow, tucked down to its handle', () => {
    const s = dock._flowStateForTests();
    expect(JSON.stringify(s.doc)).toContain('From the other window');
    expect(s.mode).toBe('min');
  });

  it("another window's edit shows up here", async () => {
    const next = newFlowDoc('advantage');
    setCellText(activeSheet(next), 2, 1, 'Typed in window two');
    other.postMessage({
      from: 'window-two',
      // Saved there, so starting a new flow here asks nothing.
      shared: { doc: next, fileName: 'Round 1.xlsx', handle: null, dirty: false, autosave: true, foreign: false, claimer: null },
      stack: { op: 'reset' },
    });
    await waitFor(() => JSON.stringify(dock._flowStateForTests().doc).includes('Typed in window two'));
  });

  it('edits here reach the other windows', async () => {
    const got: unknown[] = [];
    other.onmessage = (e) => got.push(e.data);
    await dock.newFlow();
    // The pop-up: 0 is a blank flow.
    document.querySelector<HTMLButtonElement>('.pmd-flow-preset-pick')!.click();
    await waitFor(() => got.length > 0);
    const msg = got[got.length - 1] as { stack: { op: string }; shared: { doc: unknown } };
    expect(msg.stack.op).toBe('reset');
    expect(msg.shared.doc).toBeTruthy();
    other.onmessage = null;
  });

  it('making a preset leaves the open flow alone, and a new flow can start from it', async () => {
    const q = <T extends HTMLElement = HTMLButtonElement>(sel: string): T => document.querySelector<T>(sel)!;
    await new Promise((r) => setTimeout(r, 350)); // the debounced write
    const before = localStorage.getItem(SHARED_KEY);
    await dock.newFlow();
    q('.pmd-flow-preset-make').click();
    expect(q('.pmd-flow-preset-pill')).toBeTruthy();
    q('.pmd-flow-preset-save').click();
    await waitFor(() => !!document.querySelector('.pmd-text-prompt-dialog input'));
    const input = q<HTMLInputElement>('.pmd-text-prompt-dialog input');
    input.value = 'Neg round';
    input.dispatchEvent(new KeyboardEvent('keydown', { key: 'Enter', bubbles: true }));
    await waitFor(() => !document.querySelector('.pmd-flow-preset-pill'));
    expect(JSON.parse(localStorage.getItem('pmd-flow-presets')!)).toHaveLength(1);
    await new Promise((r) => setTimeout(r, 350));
    expect(JSON.parse(localStorage.getItem(SHARED_KEY)!).doc.sheets).toEqual(JSON.parse(before!).doc.sheets);

    await dock.newFlow();
    const rows = [...document.querySelectorAll('.pmd-flow-preset-pick strong')].map((r) => r.textContent);
    expect(rows).toEqual(['Blank flow', 'Neg round']);
    q('.pmd-route-x').click();
  });

  it('a flow opened elsewhere shows as the bar here, and an open one stays open', async () => {
    const send = (): void =>
      other.postMessage({
        from: 'window-two',
        shared: { doc: newFlowDoc('advantage'), fileName: null, handle: null, dirty: false, autosave: true, foreign: false, claimer: null },
        stack: { op: 'reset' },
      });
    const settle = () => new Promise((r) => setTimeout(r, 50));
    const open = dock._flowStateForTests().mode;
    expect(open).toBe('open');
    send();
    await settle();
    expect(dock._flowStateForTests().mode).toBe('open');
  });

  it('closing the flow closes it everywhere, and one from elsewhere comes back as the bar', async () => {
    document.querySelector<HTMLButtonElement>('.pmd-flow-bar .pmd-pane-chip-close')!.click();
    await waitFor(() => dock._flowStateForTests().doc === null);
    expect(dock._flowStateForTests().mode).toBe('hidden');
    expect(JSON.parse(localStorage.getItem(SHARED_KEY)!).doc).toBeNull();
    other.postMessage({
      from: 'window-two',
      shared: { doc: newFlowDoc('advantage'), fileName: null, handle: null, dirty: false, autosave: true, foreign: false, claimer: null },
      stack: { op: 'reset' },
    });
    await waitFor(() => dock._flowStateForTests().mode === 'min');
  });
});
