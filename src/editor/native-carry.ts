/**
 * What moves between this app and CardMirror Native besides settings and
 * the shared card files: the lists this app keeps in localStorage and the
 * open flow. Each switch sends the whole set (the "carry") in the note the
 * two apps pass each other; whoever receives it merges it into its own.
 *
 * Merging needs to tell "removed there" from "never had it", because either
 * app can also be opened on its own between switches. So the receiver also
 * keeps each app's set as it was after the last switch (the "base"): what
 * differs from an app's own base was changed in that app since.
 *
 * Native's half is `rust/crates/app/src/app/carry.rs`. The two have to agree.
 * No imports beyond the flow's data model: this runs before the rest of the
 * app reads its lists (native-return.ts).
 */

import { coerceFlowDoc } from './flow/flow-model.js';

export type Json = null | boolean | number | string | Json[] | { [k: string]: Json };
type Obj = { [k: string]: Json };

export interface Carry {
  recents: Json[];
  exports: Json[];
  workspaces: Json[];
  savedLayout: Json;
  pins: Json[];
  saveLocations: Json[];
  dictionary: Json[];
  autosaveOff: Json[];
  layPaths: Json[];
  flowPaths: Json[];
  flow: Json;
  flowRecents: Json[];
  flowPresets: Json[];
  /** The windows open as it was sent (a workspace snapshot). Not merged. */
  layout: Json;
}

/** Each app's carry after the last switch. */
export interface CarryBase {
  electron?: Partial<Carry> | null;
  native?: Partial<Carry> | null;
}

const MAX_PRESETS = 8;

/** Lists of entries: their storage key, what tells two entries apart, when an
 *  entry last changed, and how many are kept. */
interface ListRule {
  field: 'recents' | 'exports' | 'workspaces' | 'pins' | 'saveLocations' | 'dictionary' | 'autosaveOff' | 'flowRecents';
  store: string;
  id: (e: Json) => string | null;
  at?: (e: Json) => number;
  max?: number;
}
const obj = (e: Json): Obj => (e && typeof e === 'object' && !Array.isArray(e) ? e : {});
const by =
  (k: string) =>
  (e: Json): string | null => {
    const v = obj(e)[k];
    return typeof v === 'string' && v ? v : null;
  };
const num = (v: Json | undefined): number => (typeof v === 'number' ? v : 0);
const text = (e: Json): string | null => (typeof e === 'string' && e ? e : null);

const LISTS: ListRule[] = [
  { field: 'recents', store: 'pmd-recent-files', id: by('handle'), at: (e) => num(obj(e)['lastOpenedAt']), max: 10 },
  { field: 'exports', store: 'pmd-recent-exports', id: by('handle'), at: (e) => num(obj(e)['lastOpenedAt']), max: 5 },
  { field: 'workspaces', store: 'pmd-recent-workspaces', id: by('id'), at: (e) => num(obj(e)['closedAt']), max: 5 },
  { field: 'saveLocations', store: 'pmd-save-locations', id: by('dir'), at: (e) => Math.max(num(obj(e)['lastSavedAt']), num(obj(e)['pinnedAt'])) },
  { field: 'flowRecents', store: 'pmd-flow-recents', id: by('path'), at: (e) => num(obj(e)['at']), max: 12 },
  { field: 'pins', store: 'pmd-pins', id: text },
  { field: 'dictionary', store: 'pmd-user-dictionary', id: text },
  { field: 'autosaveOff', store: 'pmd-autosave-paths-off', id: text },
];
/** Unpinned save folders kept (`save-locations-store.ts`). */
const MAX_UNPINNED = 5;

const LAYOUT = 'pmd-saved-layout';
const LAY = 'pmd-lay-speaking-paths';
const FLOW_TIMES = 'pmd-flow-speaking-paths';
const FLOW = 'pmd-flow-shared';
const PRESETS = 'pmd-flow-presets';

function read(key: string): Json {
  try {
    return JSON.parse(localStorage.getItem(key) ?? 'null') as Json;
  } catch {
    return null;
  }
}
const list = (v: Json | undefined): Json[] => (Array.isArray(v) ? v : []);

/** This app's set as stored right now. `layout`: the open windows. */
export function collectCarry(layout: unknown): Carry {
  const out = { layout: (layout ?? null) as Json } as Carry;
  for (const r of LISTS) out[r.field] = list(r.field === 'pins' ? obj(read(r.store))['manualPins'] : read(r.store));
  out.savedLayout = read(LAYOUT);
  out.layPaths = list(read(LAY));
  out.flowPaths = list(read(FLOW_TIMES));
  out.flow = read(FLOW);
  out.flowPresets = list(read(PRESETS));
  return out;
}

/** Same content, whatever order the keys are in. */
export function same(a: Json | undefined, b: Json | undefined): boolean {
  if (a === b) return true;
  if (!a || !b || typeof a !== 'object' || typeof b !== 'object' || Array.isArray(a) !== Array.isArray(b)) return false;
  if (Array.isArray(a)) return a.length === (b as Json[]).length && a.every((v, i) => same(v, (b as Json[])[i]));
  const [x, y] = [a, b as Obj];
  const keys = Object.keys(x);
  return keys.length === Object.keys(y).length && keys.every((k) => k in y && same(x[k], y[k]));
}

/** One entry: mine, theirs, and what each was after the last switch.
 *  Undefined is "not there". `newer` picks when both changed. */
function pick<T extends Json>(
  mine: T | undefined,
  theirs: T | undefined,
  mineWas: T | undefined,
  theirsWas: T | undefined,
  newer: (mine: T, theirs: T) => T,
): T | undefined {
  if (same(theirs, theirsWas)) return mine;
  if (same(mine, mineWas)) return theirs;
  // Both changed: a change beats a removal.
  if (mine === undefined) return theirs;
  if (theirs === undefined) return mine;
  return newer(mine, theirs);
}

type Entries = Map<string, Json>;
function entries(items: Json | undefined, id: (e: Json) => string | null): Entries {
  const m: Entries = new Map();
  for (const e of list(items)) {
    const k = id(e);
    if (k !== null && !m.has(k)) m.set(k, e);
  }
  return m;
}

function mergeEntries(mine: Entries, theirs: Entries, mineWas: Entries, theirsWas: Entries, newer: (a: Json, b: Json) => Json): Entries {
  const out: Entries = new Map();
  for (const k of new Set([...mine.keys(), ...theirs.keys()])) {
    const v = pick(mine.get(k), theirs.get(k), mineWas.get(k), theirsWas.get(k), newer);
    if (v !== undefined) out.set(k, v);
  }
  return out;
}

/** The part of a flow a person would call the flow, comparable. */
function flowCore(f: Json | undefined): Json {
  const o = obj(f ?? null);
  const doc = coerceFlowDoc(o['doc']);
  if (!doc) return null;
  // Which tab is showing isn't a change to the flow.
  const { activeSheet: _tab, ...rest } = doc;
  return { doc: rest as unknown as Json, handle: o['handle'] ?? null, dirty: o['dirty'] === true };
}

export interface Merged {
  carry: Carry;
  /** Both apps had a flow with unsaved changes: this app's own was put with
   *  the flow presets under this name, or (null name) kept, with the other
   *  left in Native. */
  flowClash: { kept: string | null } | null;
}

const baseName = (f: Json): string => String(obj(f)['fileName'] ?? '').replace(/\.xlsx$/i, '') || 'Untitled flow';

/** Merge what the other app sent into this one's. `newId` makes ids. */
export function mergeCarry(
  mine: Carry,
  theirs: Partial<Carry>,
  mineWas: Partial<Carry>,
  theirsWas: Partial<Carry>,
  newId: () => string,
): Merged {
  const carry: Carry = { ...mine, layout: theirs.layout ?? null };
  for (const r of LISTS) {
    const at = r.at;
    const m = [
      ...mergeEntries(
        entries(mine[r.field], r.id),
        entries(theirs[r.field], r.id),
        entries(mineWas[r.field], r.id),
        entries(theirsWas[r.field], r.id),
        (a, b) => (at && at(a) > at(b) ? a : b),
      ).values(),
    ];
    if (at) m.sort((a, b) => at(b) - at(a));
    if (r.field === 'saveLocations') {
      const pinned = m.filter((e) => typeof obj(e)['pinnedAt'] === 'number');
      carry.saveLocations = [...pinned, ...m.filter((e) => !pinned.includes(e)).slice(0, MAX_UNPINNED)];
    } else {
      carry[r.field] = r.max ? m.slice(0, r.max) : m;
    }
  }

  // Lay or flow reading speed: one choice per file, kept as two lists.
  const speeds = (c: Partial<Carry>): Entries =>
    new Map([...entries(c.flowPaths, text).keys()].map((p) => [p, 'flow'] as [string, Json]).concat([...entries(c.layPaths, text).keys()].map((p) => [p, 'lay'])));
  const speed = [...mergeEntries(speeds(mine), speeds(theirs), speeds(mineWas), speeds(theirsWas), (_a, b) => b)];
  carry.layPaths = speed.filter(([, v]) => v === 'lay').map(([p]) => p);
  carry.flowPaths = speed.filter(([, v]) => v === 'flow').map(([p]) => p);

  const one = (v: Json | undefined): Json | undefined => v ?? undefined;
  carry.savedLayout =
    pick(one(mine.savedLayout), one(theirs.savedLayout), one(mineWas.savedLayout), one(theirsWas.savedLayout), (a, b) =>
      num(obj(a)['savedAt']) > num(obj(b)['savedAt']) ? a : b,
    ) ?? null;

  // A preset edited in both apps is two presets, while there is room.
  const extra: Json[] = [];
  const presets = [
    ...mergeEntries(
      entries(mine.flowPresets, by('id')),
      entries(theirs.flowPresets, by('id')),
      entries(mineWas.flowPresets, by('id')),
      entries(theirsWas.flowPresets, by('id')),
      (a, b) => {
        if (!same(a, b)) extra.push({ ...obj(b), id: newId() });
        return a;
      },
    ).values(),
  ];
  carry.flowPresets = [...presets, ...extra].slice(0, MAX_PRESETS);

  // The flow.
  const [m, t] = [flowCore(mine.flow), flowCore(theirs.flow)];
  let flowClash: Merged['flowClash'] = null;
  if (same(t, flowCore(theirsWas.flow))) {
    carry.flow = mine.flow; // not touched there
  } else if (same(m, flowCore(mineWas.flow)) || !m) {
    carry.flow = theirs.flow ?? null;
  } else if (!t || same(m, t)) {
    carry.flow = mine.flow;
  } else if (!obj(m)['dirty'] && obj(m)['handle']) {
    carry.flow = theirs.flow ?? null; // its file has all of it
  } else if (!obj(t)['dirty'] && obj(t)['handle']) {
    carry.flow = mine.flow;
  } else if (carry.flowPresets.length < MAX_PRESETS) {
    const name = `${baseName(mine.flow)} (kept)`;
    carry.flowPresets = [...carry.flowPresets, { id: newId(), name, doc: obj(mine.flow)['doc'] ?? null }];
    carry.flow = theirs.flow ?? null;
    flowClash = { kept: name };
  } else {
    carry.flow = mine.flow;
    flowClash = { kept: null };
  }
  return { carry, flowClash };
}

/** Store a merged set as this app's own. */
export function storeCarry(c: Carry): void {
  const put = (key: string, v: Json): void => {
    // What didn't change is left as it was, byte for byte.
    if (same(read(key), v)) return;
    if (v === null) localStorage.removeItem(key);
    else localStorage.setItem(key, JSON.stringify(v));
  };
  for (const r of LISTS) {
    if (r.field === 'pins') put(r.store, { usage: {}, ...obj(read(r.store)), manualPins: c.pins });
    else put(r.store, c[r.field]);
  }
  put(LAYOUT, c.savedLayout);
  put(LAY, c.layPaths);
  put(FLOW_TIMES, c.flowPaths);
  put(PRESETS, c.flowPresets);
  put(FLOW, c.flow);
}
