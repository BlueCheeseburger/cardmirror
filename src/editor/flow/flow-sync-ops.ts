/**
 * Co-flowing, the pure part: turning edits to a flow into small operations,
 * merging operations from other people, and undoing only your own change.
 *
 * Every operation sets one thing (a cell, a tab's name, the tab order …) and
 * carries a stamp (a Lamport counter plus the writer's id). When two people
 * set the same thing, the higher stamp wins on every machine, whatever order
 * the operations arrive in, so everyone ends up with the same flow. A cell is
 * the smallest unit: two people typing in the same cell at once keep one
 * version, but typing in different cells never collides.
 *
 * No DOM and no network: flow-session.ts carries these over the relay.
 */

import {
  FLOW_COLUMNS,
  MAX_ROWS,
  cleanColumns,
  cloneDoc,
  coerceArrows,
  coerceCell,
  pfFirstSide,
  swapPfOrder,
  type FlowArrow,
  type FlowCell,
  type FlowDoc,
  type FlowSheet,
  type FlowSide,
} from './flow-model.js';

export interface Stamp {
  c: number;
  id: string;
}

interface SheetHead {
  id: string;
  name: string;
  side: FlowSide;
  rows: number;
}

export type FlowOp =
  | { t: 'add'; sheet: SheetHead; st: Stamp }
  | { t: 'del'; s: string; st: Stamp }
  | { t: 'sheet'; s: string; name: string; side: FlowSide; st: Stamp }
  | { t: 'rows'; s: string; n: number; st: Stamp }
  | { t: 'order'; ids: string[]; st: Stamp }
  /** The flow's speech columns (null: policy's). */
  | { t: 'cols'; names: string[] | null; st: Stamp }
  | { t: 'cell'; s: string; k: string; v: FlowCell | null; st: Stamp }
  | { t: 'arrow'; s: string; id: string; v: FlowArrow | null; st: Stamp };

/** What each stamped thing was last set by. */
export type Stamps = Map<string, Stamp>;

/** Source of fresh stamps for this writer. */
export interface Clock {
  id: string;
  /** Highest counter seen so far. */
  c: number;
}

export function nextStamp(clock: Clock): Stamp {
  clock.c += 1;
  return { c: clock.c, id: clock.id };
}

function newer(a: Stamp, b: Stamp | undefined): boolean {
  return !b || a.c > b.c || (a.c === b.c && a.id > b.id);
}

function stampKey(op: FlowOp): string {
  switch (op.t) {
    case 'add':
      return `a|${op.sheet.id}`;
    case 'del':
      return `d|${op.s}`;
    case 'sheet':
      return `p|${op.s}`;
    case 'rows':
      return `r|${op.s}`;
    case 'order':
      return 'o';
    case 'cols':
      return 'k';
    case 'cell':
      return `c|${op.s}|${op.k}`;
    case 'arrow':
      return `w|${op.s}|${op.id}`;
  }
}

// ── Diff ────────────────────────────────────────────────────────────────────

const same = (a: unknown, b: unknown): boolean => JSON.stringify(a ?? null) === JSON.stringify(b ?? null);

function headOf(s: FlowSheet): SheetHead {
  return { id: s.id, name: s.name, side: s.side, rows: s.rows };
}

/** The operations that turn `prev` into `next` (the active tab is each
 *  person's own and isn't compared). */
export function diffDocs(prev: FlowDoc, next: FlowDoc, clock: Clock): FlowOp[] {
  const ops: FlowOp[] = [];
  const before = new Map(prev.sheets.map((s) => [s.id, s]));
  const after = new Map(next.sheets.map((s) => [s.id, s]));
  for (const s of prev.sheets) if (!after.has(s.id)) ops.push({ t: 'del', s: s.id, st: nextStamp(clock) });
  for (const s of next.sheets) {
    const was = before.get(s.id);
    if (!was) {
      ops.push({ t: 'add', sheet: headOf(s), st: nextStamp(clock) });
      for (const [k, v] of Object.entries(s.cells)) ops.push({ t: 'cell', s: s.id, k, v, st: nextStamp(clock) });
      for (const a of s.arrows) ops.push({ t: 'arrow', s: s.id, id: a.id, v: a, st: nextStamp(clock) });
      continue;
    }
    if (was.name !== s.name || was.side !== s.side) {
      ops.push({ t: 'sheet', s: s.id, name: s.name, side: s.side, st: nextStamp(clock) });
    }
    if (was.rows !== s.rows) ops.push({ t: 'rows', s: s.id, n: s.rows, st: nextStamp(clock) });
    for (const k of new Set([...Object.keys(was.cells), ...Object.keys(s.cells)])) {
      const a = was.cells[k];
      const b = s.cells[k];
      if (!same(a, b)) ops.push({ t: 'cell', s: s.id, k, v: b ?? null, st: nextStamp(clock) });
    }
    const oldArrows = new Map(was.arrows.map((a) => [a.id, a]));
    const newArrows = new Map(s.arrows.map((a) => [a.id, a]));
    for (const id of new Set([...oldArrows.keys(), ...newArrows.keys()])) {
      const a = oldArrows.get(id);
      const b = newArrows.get(id);
      if (!same(a, b)) ops.push({ t: 'arrow', s: s.id, id, v: b ?? null, st: nextStamp(clock) });
    }
  }
  if (!same(prev.columns, next.columns)) ops.push({ t: 'cols', names: next.columns ?? null, st: nextStamp(clock) });
  const kept = prev.sheets.filter((s) => after.has(s.id)).map((s) => s.id);
  const ids = next.sheets.map((s) => s.id);
  if (!same(kept, ids)) ops.push({ t: 'order', ids, st: nextStamp(clock) });
  return ops;
}

// ── Merge ───────────────────────────────────────────────────────────────────

/** Note the stamps of `ops` and return the ones that win (newer than what
 *  that thing was last set by). Also moves the clock past everything seen. */
export function acceptOps(stamps: Stamps, clock: Clock, ops: readonly FlowOp[]): FlowOp[] {
  const won: FlowOp[] = [];
  for (const op of ops) {
    clock.c = Math.max(clock.c, op.st.c);
    const key = stampKey(op);
    // A deleted tab stays deleted (a new tab gets a new id).
    if (op.t !== 'del' && 's' in op && stamps.has(`d|${op.s}`)) continue;
    if (op.t === 'add' && stamps.has(`d|${op.sheet.id}`)) continue;
    if (!newer(op.st, stamps.get(key))) continue;
    stamps.set(key, op.st);
    won.push(op);
  }
  return won;
}

/** Apply operations that `acceptOps` let through. Mutates `doc`. */
export function applyOps(doc: FlowDoc, ops: readonly FlowOp[]): void {
  const sheet = (id: string): FlowSheet | undefined => doc.sheets.find((s) => s.id === id);
  for (const op of ops) {
    switch (op.t) {
      case 'add':
        if (!sheet(op.sheet.id)) {
          doc.sheets.push({ ...op.sheet, rows: clampRows(op.sheet.rows), cells: {}, arrows: [] });
        }
        break;
      case 'del': {
        const i = doc.sheets.findIndex((s) => s.id === op.s);
        if (i >= 0 && doc.sheets.length > 1) doc.sheets.splice(i, 1);
        break;
      }
      case 'sheet': {
        const s = sheet(op.s);
        if (s) {
          s.name = op.name;
          s.side = op.side;
        }
        break;
      }
      case 'rows': {
        const s = sheet(op.s);
        if (s) s.rows = clampRows(op.n);
        break;
      }
      case 'order': {
        const byId = new Map(doc.sheets.map((s) => [s.id, s]));
        const ordered = op.ids.map((id) => byId.get(id)).filter((s): s is FlowSheet => !!s);
        const rest = doc.sheets.filter((s) => !op.ids.includes(s.id));
        doc.sheets = [...ordered, ...rest];
        break;
      }
      case 'cols': {
        const cols = cleanColumns(op.names);
        if (cols && cols.join('|') !== FLOW_COLUMNS.join('|')) doc.columns = cols;
        else delete doc.columns;
        break;
      }
      case 'cell': {
        const s = sheet(op.s);
        if (!s) break;
        if (op.v) s.cells[op.k] = coerceCell(op.v);
        else delete s.cells[op.k];
        break;
      }
      case 'arrow': {
        const s = sheet(op.s);
        if (!s) break;
        s.arrows = s.arrows.filter((a) => a.id !== op.id);
        const [arrow] = op.v ? coerceArrows([op.v]) : [];
        if (arrow) s.arrows.push(arrow);
        break;
      }
    }
  }
  if (!doc.sheets.some((s) => s.id === doc.activeSheet)) doc.activeSheet = doc.sheets[0]?.id ?? doc.activeSheet;
}

function clampRows(n: number): number {
  return Math.max(1, Math.min(MAX_ROWS, Math.floor(Number.isFinite(n) ? n : 1)));
}

/** A doc with no tabs, the starting point for sending a whole flow. */
export function emptyDoc(): FlowDoc {
  return { v: 1, sheets: [], activeSheet: '' };
}

// ── Undo ────────────────────────────────────────────────────────────────────

/** Take back one change (`before` → `after`) on top of `current`, which may
 *  have other people's edits since: only what that change touched goes back,
 *  and only those cells. With no one else editing it simply returns
 *  `before`. Redo is the same call with the two swapped. `gutter`: see
 *  `swapPfOrder`. */
export function revertChange(current: FlowDoc, before: FlowDoc, after: FlowDoc, gutter = 0): FlowDoc {
  const out = cloneDoc(current);
  const order = pfFirstSide(after.columns);
  if (order && pfFirstSide(before.columns) && !same(before.columns, after.columns)) {
    // The change switched a PF flow's speaking order, and nothing else.
    if (pfFirstSide(out.columns) === order) swapPfOrder(out, gutter);
    return out;
  }
  if (order && pfFirstSide(out.columns) && !same(out.columns, after.columns)) {
    // Someone else has switched it since: look at the change in today's order.
    before = cloneDoc(before);
    after = cloneDoc(after);
    swapPfOrder(before, gutter);
    swapPfOrder(after, gutter);
  }
  const was = new Map(before.sheets.map((s) => [s.id, s]));
  const now = new Map(after.sheets.map((s) => [s.id, s]));
  const find = (id: string): FlowSheet | undefined => out.sheets.find((s) => s.id === id);
  for (const [id, b] of was) {
    const a = now.get(id);
    if (!a) {
      // The change deleted this tab: bring it back where it was.
      if (!find(id)) out.sheets.splice(Math.min(before.sheets.indexOf(b), out.sheets.length), 0, cloneDoc({ v: 1, sheets: [b], activeSheet: id }).sheets[0]!);
      continue;
    }
    const s = find(id);
    if (!s) continue;
    if (b.name !== a.name) s.name = b.name;
    if (b.side !== a.side) s.side = b.side;
    for (const k of new Set([...Object.keys(b.cells), ...Object.keys(a.cells)])) {
      if (same(b.cells[k], a.cells[k])) continue;
      if (b.cells[k]) s.cells[k] = { ...b.cells[k]! };
      else delete s.cells[k];
    }
    for (const id2 of new Set([...b.arrows.map((x) => x.id), ...a.arrows.map((x) => x.id)])) {
      const x = b.arrows.find((r) => r.id === id2);
      const y = a.arrows.find((r) => r.id === id2);
      if (same(x, y)) continue;
      s.arrows = s.arrows.filter((r) => r.id !== id2);
      if (x) s.arrows.push({ ...x });
    }
    if (b.rows !== a.rows) {
      const used = Object.keys(s.cells).reduce((m, k) => Math.max(m, Number(k.split(':')[0]) + 1), 0);
      s.rows = Math.min(MAX_ROWS, Math.max(b.rows, used));
    }
  }
  // The change added this tab: take it away again.
  for (const id of now.keys()) {
    if (!was.has(id)) {
      const i = out.sheets.findIndex((s) => s.id === id);
      if (i >= 0 && out.sheets.length > 1) out.sheets.splice(i, 1);
    }
  }
  const oldOrder = before.sheets.filter((s) => now.has(s.id)).map((s) => s.id);
  const newOrder = after.sheets.filter((s) => was.has(s.id)).map((s) => s.id);
  if (!same(oldOrder, newOrder)) {
    const ordered = oldOrder.map((id) => find(id)).filter((s): s is FlowSheet => !!s);
    out.sheets = [...ordered, ...out.sheets.filter((s) => !oldOrder.includes(s.id))];
  }
  if (!out.sheets.some((s) => s.id === out.activeSheet)) out.activeSheet = out.sheets[0]?.id ?? out.activeSheet;
  return out;
}
