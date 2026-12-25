// @vitest-environment jsdom
import { beforeEach, describe, expect, it, vi } from 'vitest';
import { collectCarry, mergeCarry, same, storeCarry, type Carry, type Json } from '../../src/editor/native-carry.js';

const empty = (): Carry => collectCarry(null);
const set = (over: Partial<Carry>): Carry => ({ ...empty(), ...over });
let n = 0;
const id = (): string => `new${++n}`;
const recent = (p: string, at: number): Json => ({ handle: p, filename: p.slice(1), format: 'docx', lastOpenedAt: at });
const flowDoc = (text: string): Json => ({ v: 1, sheets: [{ id: 's1', name: 'Case', side: 'aff', rows: 100, cells: { '0:0': { text } }, arrows: [] }], activeSheet: 's1' });
const flow = (text: string, over: Record<string, Json> = {}): Json => ({ doc: flowDoc(text), fileName: null, handle: null, dirty: true, autosave: true, foreign: false, coflow: null, ...over });

beforeEach(() => {
  localStorage.clear();
  n = 0;
});

describe('merging what came from CardMirror Native', () => {
  it('takes everything into empty lists, and keeps both apps’ own the first time', () => {
    const { carry } = mergeCarry(set({ dictionary: ['mine'], recents: [recent('/a', 1)] }), { dictionary: ['theirs'], recents: [recent('/a', 5), recent('/b', 3)], pins: ['/p'] }, {}, {}, id);
    expect(carry.dictionary).toEqual(['mine', 'theirs']);
    expect(carry.recents).toEqual([recent('/a', 5), recent('/b', 3)]);
    expect(carry.pins).toEqual(['/p']);
  });

  it('carries a removal made there, and keeps what was added here since', () => {
    const was = { dictionary: ['a', 'b', 'c'], pins: ['/x'], autosaveOff: ['/off'] };
    const { carry } = mergeCarry(set({ ...was, dictionary: ['a', 'b', 'c', 'here'] }), { dictionary: ['a', 'c', 'there'], pins: [], autosaveOff: [] }, was, was, id);
    expect(carry.dictionary).toEqual(['a', 'c', 'here', 'there']);
    expect(carry.pins).toEqual([]);
    expect(carry.autosaveOff).toEqual([]);
  });

  it('keeps a removal made here when the other app did nothing', () => {
    // The two apps differed after the last switch: neither side changed that.
    const { carry } = mergeCarry(set({ dictionary: ['a'] }), { dictionary: ['a', 'b'] }, { dictionary: ['a', 'b'] }, { dictionary: ['a', 'b'] }, id);
    expect(carry.dictionary).toEqual(['a']);
  });

  it('keeps the lists as short as each app does', () => {
    const many = Array.from({ length: 10 }, (_, i) => recent(`/m${i}`, i));
    const { carry } = mergeCarry(set({ recents: many }), { recents: [recent('/new', 99)] }, {}, {}, id);
    expect(carry.recents).toHaveLength(10);
    expect(carry.recents[0]).toEqual(recent('/new', 99));
    const dir = (d: string, at: number, pin: number | null = null): Json => ({ dir: d, lastSavedAt: at, pinnedAt: pin });
    const saved = mergeCarry(set({ saveLocations: [dir('/pin', 1, 1), ...[2, 3, 4, 5].map((i) => dir(`/${i}`, i))] }), { saveLocations: [dir('/8', 8), dir('/9', 9)] }, {}, {}, id).carry.saveLocations;
    expect(saved.map((e) => (e as { dir: string }).dir)).toEqual(['/pin', '/9', '/8', '/5', '/4', '/3']);
  });

  it('moves a file between lay and flow speed rather than listing it in both', () => {
    const was = { layPaths: ['/a'], flowPaths: ['/b'] };
    const { carry } = mergeCarry(set(was), { layPaths: ['/b'], flowPaths: ['/a'] }, was, was, id);
    expect([carry.layPaths, carry.flowPaths]).toEqual([['/b'], ['/a']]);
  });

  it('keeps both versions of a preset edited in both apps', () => {
    const p = (t: string): Json => ({ id: 'p', name: 'Pre', doc: flowDoc(t) });
    const { carry } = mergeCarry(set({ flowPresets: [p('here')] }), { flowPresets: [p('there')] }, { flowPresets: [p('old')] }, { flowPresets: [p('old')] }, id);
    expect(carry.flowPresets).toEqual([p('here'), { ...(p('there') as object), id: 'new1' }]);
  });
});

describe('the flow', () => {
  it('brings unsaved work back over the copy that was handed over', () => {
    const was = { flow: flow('old') };
    const { carry, flowClash } = mergeCarry(set(was), { flow: flow('worked on') }, was, was, id);
    expect(carry.flow).toEqual(flow('worked on'));
    expect(flowClash).toBeNull();
    // Closed there: closed here.
    expect(mergeCarry(set(was), { flow: null }, was, was, id).carry.flow).toBeNull();
  });

  it('leaves this app’s newer flow alone when the other didn’t touch its own', () => {
    const was = { flow: flow('old') };
    // Only which tab is showing changed there.
    const looked = flow('old', { doc: { ...(flowDoc('old') as object), activeSheet: 'x' } as Json, claimer: 'w' });
    const got = mergeCarry(set({ flow: flow('mine') }), { flow: looked }, was, was, id);
    expect(got.carry.flow).toEqual(flow('mine'));
    expect(got.flowClash).toBeNull();
  });

  it('keeps both when both have unsaved changes', () => {
    const was = { flow: flow('old') };
    const got = mergeCarry(set({ flow: flow('mine', { fileName: 'Round 1.xlsx' }) }), { flow: flow('theirs') }, was, was, id);
    expect(got.carry.flow).toEqual(flow('theirs'));
    expect(got.carry.flowPresets).toEqual([{ id: 'new1', name: 'Round 1 (kept)', doc: flowDoc('mine') }]);
    expect(got.flowClash).toEqual({ kept: 'Round 1 (kept)' });
    // No room for another preset: nothing here is replaced.
    const full = Array.from({ length: 8 }, (_, i) => ({ id: `p${i}`, name: 'P', doc: flowDoc('p') })) as Json[];
    const stuck = mergeCarry(set({ flow: flow('mine'), flowPresets: full }), { flow: flow('theirs'), flowPresets: full }, was, was, id);
    expect(stuck.carry.flow).toEqual(flow('mine'));
    expect(stuck.flowClash).toEqual({ kept: null });
  });

  it('doesn’t ask about a flow whose file has all of it', () => {
    const saved = flow('mine', { dirty: false, handle: '/f.xlsx' });
    expect(mergeCarry(set({ flow: saved }), { flow: flow('theirs') }, {}, {}, id).carry.flow).toEqual(flow('theirs'));
    expect(mergeCarry(set({ flow: flow('mine') }), { flow: saved }, {}, {}, id)).toMatchObject({ carry: { flow: flow('mine') }, flowClash: null });
  });
});

describe('storing', () => {
  it('round-trips, keeps how often files were used, and rewrites nothing that is the same', () => {
    localStorage.setItem('pmd-pins', JSON.stringify({ manualPins: ['/a'], usage: { '/a': { count: 3, lastAt: 1 } } }));
    localStorage.setItem('pmd-flow-shared', JSON.stringify(flow('x')));
    const c = collectCarry(null);
    const put = vi.spyOn(Storage.prototype, 'setItem');
    storeCarry(c);
    expect(put.mock.calls.map(([k]) => k).filter((k) => k === 'pmd-pins' || k === 'pmd-flow-shared')).toEqual([]);
    put.mockRestore();
    storeCarry({ ...c, pins: ['/b'], dictionary: ['word'], flow: null });
    expect(JSON.parse(localStorage.getItem('pmd-pins')!)).toEqual({ manualPins: ['/b'], usage: { '/a': { count: 3, lastAt: 1 } } });
    expect(localStorage.getItem('pmd-user-dictionary')).toBe('["word"]');
    expect(localStorage.getItem('pmd-flow-shared')).toBeNull();
  });

  it('compares by content', () => {
    expect(same({ a: 1, b: [1, { c: 2 }] }, { b: [1, { c: 2 }], a: 1 })).toBe(true);
    expect(same({ a: 1 }, { a: 1, b: null })).toBe(false);
    expect(same([], {})).toBe(false);
  });
});

describe('the first window of a session', () => {
  it('merges the note, remembers both sides, and offers the windows once', async () => {
    const { receiveFromNative, takeReturnedLayout } = await import('../../src/editor/native-return.js');
    localStorage.setItem('pmd-user-dictionary', '["here"]');
    localStorage.setItem('pmd-live-workspace:old', '{}');
    const windows = { savedAt: 1, windows: [{ name: null, mode: 'windows', docs: [] }], docs: [], pinned: false };
    const done = vi.fn();
    receiveFromNative({ nativeReturnNote: () => ({ carry: { dictionary: ['there'], layout: windows as unknown as Json }, base: {}, fresh: true }), nativeReturnDone: done }, id);
    expect(JSON.parse(localStorage.getItem('pmd-user-dictionary')!)).toEqual(['here', 'there']);
    expect(localStorage.getItem('pmd-live-workspace:old')).toBeNull();
    expect(JSON.parse(localStorage.getItem('pmd-last-workspace')!)).toEqual(windows);
    expect(takeReturnedLayout()).toEqual(windows);
    expect(takeReturnedLayout()).toBeNull();
    const base = done.mock.calls[0]![0];
    expect(base.electron.dictionary).toEqual(['here', 'there']);
    expect(base.native.dictionary).toEqual(['there']);
    // An old note still counts, but opens nothing.
    receiveFromNative({ nativeReturnNote: () => ({ carry: { layout: windows as unknown as Json }, base: {}, fresh: false }) }, id);
    expect(takeReturnedLayout()).toBeNull();
    receiveFromNative(undefined, id);
  });
});
