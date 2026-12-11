import { describe, expect, it } from 'vitest';
import { cloneDoc, makeSheet, newFlowDoc, setCell, setCellText, type FlowDoc } from '../../src/editor/flow/flow-model.js';
import { acceptOps, applyOps, diffDocs, emptyDoc, revertChange, type Clock, type FlowOp, type Stamps } from '../../src/editor/flow/flow-sync-ops.js';

/** One person's copy of the flow and what they know about stamps. */
function replica(id: string, from: FlowDoc) {
  const clock: Clock = { id, c: 0 };
  const stamps: Stamps = new Map();
  let base = cloneDoc(emptyDoc());
  const boot = diffDocs(base, from, { id: 'boot', c: 0 });
  applyOps(base, acceptOps(stamps, clock, boot));
  return {
    doc: cloneDoc(base),
    /** Change the flow here; returns the operations to send. */
    edit(fn: (d: FlowDoc) => void): FlowOp[] {
      fn(this.doc);
      const ops = diffDocs(base, this.doc, clock);
      applyOps(base, acceptOps(stamps, clock, ops));
      return ops;
    },
    /** Take operations from someone else. */
    receive(ops: FlowOp[]): void {
      const won = acceptOps(stamps, clock, ops);
      applyOps(base, won);
      applyOps(this.doc, won);
    },
  };
}

/** The flow with its cells in a fixed order, so equal flows compare equal. */
const strip = (d: FlowDoc) =>
  JSON.stringify(d.sheets.map((s) => ({ ...s, cells: Object.fromEntries(Object.entries(s.cells).sort(([a], [b]) => a.localeCompare(b))) })));

function seed(): FlowDoc {
  const d = newFlowDoc();
  setCellText(d.sheets[0]!, 0, 0, 'Inherency');
  setCellText(d.sheets[0]!, 1, 1, 'Not true');
  return d;
}

describe('co-flowing operations', () => {
  it('a diff replays into the same flow', () => {
    const a = seed();
    const b = cloneDoc(a);
    setCellText(b.sheets[0]!, 2, 2, 'Turn');
    b.sheets[1]!.name = 'Harms';
    b.sheets.splice(3, 1);
    b.sheets.push(makeSheet('Off 9'));
    const clock: Clock = { id: 'x', c: 0 };
    const copy = cloneDoc(a);
    applyOps(copy, acceptOps(new Map(), clock, diffDocs(a, b, clock)));
    expect(strip(copy)).toBe(strip(b));
  });

  it('different cells at once both stay; the same cell settles the same everywhere', () => {
    const base = seed();
    const x = replica('alice', base);
    const y = replica('bob', base);
    const fromX = x.edit((d) => {
      setCellText(d.sheets[0]!, 5, 0, 'alice types here');
      setCellText(d.sheets[0]!, 7, 2, 'alice and bob both write this cell');
    });
    const fromY = y.edit((d) => {
      setCellText(d.sheets[0]!, 6, 1, 'bob types here');
      setCellText(d.sheets[0]!, 7, 2, 'bob and alice both write this cell');
    });
    x.receive(fromY);
    y.receive(fromX);
    expect(strip(x.doc)).toBe(strip(y.doc));
    expect(x.doc.sheets[0]!.cells['5:0']!.text).toBe('alice types here');
    expect(x.doc.sheets[0]!.cells['6:1']!.text).toBe('bob types here');
  });

  it('operations arriving in a different order end the same', () => {
    const base = seed();
    const a = replica('a', base);
    const b = replica('b', base);
    const c = replica('c', base);
    const opsA = a.edit((d) => setCell(d.sheets[0]!, 3, 3, { text: 'from a' }));
    const opsB = b.edit((d) => setCell(d.sheets[0]!, 3, 3, { text: 'from b' }));
    c.receive(opsA);
    c.receive(opsB);
    const c2 = replica('c2', base);
    c2.receive(opsB);
    c2.receive(opsA);
    expect(strip(c.doc)).toBe(strip(c2.doc));
  });

  it('a tab deleted by one person stays deleted when another edits it', () => {
    const base = seed();
    const x = replica('x', base);
    const y = replica('y', base);
    const gone = base.sheets[2]!.id;
    const del = x.edit((d) => d.sheets.splice(2, 1));
    const late = y.edit((d) => setCellText(d.sheets.find((s) => s.id === gone)!, 0, 0, 'too late'));
    x.receive(late);
    y.receive(del);
    expect(x.doc.sheets.some((s) => s.id === gone)).toBe(false);
    expect(strip(x.doc)).toBe(strip(y.doc));
  });

  it('tab order and names merge', () => {
    const base = seed();
    const x = replica('x', base);
    const y = replica('y', base);
    const move = x.edit((d) => d.sheets.unshift(d.sheets.pop()!));
    const rename = y.edit((d) => (d.sheets[1]!.name = 'Renamed'));
    x.receive(rename);
    y.receive(move);
    expect(strip(x.doc)).toBe(strip(y.doc));
    expect(x.doc.sheets[0]!.name).toBe(base.sheets[base.sheets.length - 1]!.name);
    expect(x.doc.sheets.map((s) => s.name)).toContain('Renamed');
  });

  it('undo takes back only your change, not what others did since', () => {
    const start = seed();
    const mine = cloneDoc(start);
    setCellText(mine.sheets[0]!, 4, 0, 'my line');
    // Meanwhile someone else wrote elsewhere.
    const now = cloneDoc(mine);
    setCellText(now.sheets[0]!, 9, 2, 'their line');
    const undone = revertChange(now, start, mine);
    expect(undone.sheets[0]!.cells['4:0']).toBeUndefined();
    expect(undone.sheets[0]!.cells['9:2']!.text).toBe('their line');
    // Redo puts mine back and keeps theirs.
    const redone = revertChange(undone, mine, start);
    expect(redone.sheets[0]!.cells['4:0']!.text).toBe('my line');
    expect(redone.sheets[0]!.cells['9:2']!.text).toBe('their line');
  });

  it('on its own, undo gives back exactly the earlier flow', () => {
    const before = seed();
    const after = cloneDoc(before);
    setCellText(after.sheets[0]!, 0, 0, 'changed');
    after.sheets[1]!.rows = 120;
    after.sheets.splice(2, 1);
    after.sheets.push(makeSheet('New tab'));
    const back = revertChange(after, before, after);
    expect(strip(back)).toBe(strip(before));
  });
});
