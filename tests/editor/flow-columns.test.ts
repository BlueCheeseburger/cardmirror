// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { strFromU8, unzipSync, zipSync } from 'fflate';
import {
  FLOW_COLUMNS,
  PF_COLUMNS,
  PF_COLUMNS_NEG_FIRST,
  activeSheet,
  coerceFlowDoc,
  columnsForFormat,
  firstColumn,
  flowColumns,
  getCell,
  isAffColumn,
  newFlowDoc,
  pasteTsv,
  pfFirstSide,
  setCellText,
  swapPfOrder,
} from '../../src/editor/flow/flow-model.js';
import { flowToXlsx, xlsxToFlow } from '../../src/editor/flow/flow-xlsx.js';
import { applyOps, diffDocs, emptyDoc, revertChange } from '../../src/editor/flow/flow-sync-ops.js';

const COLORS = { aff: '#2563eb', neg: '#16a34a' };

describe('flow speech columns', () => {
  it('a policy flow carries no columns of its own', () => {
    const doc = newFlowDoc('advantage', columnsForFormat('policy', ''));
    expect(doc.columns).toBeUndefined();
    expect(flowColumns(doc)).toEqual(FLOW_COLUMNS);
  });

  it('a Public Forum flow has the eight PF speeches and Pro and Con tabs', () => {
    const doc = newFlowDoc('advantage', columnsForFormat('pf', ''));
    expect(flowColumns(doc)).toEqual(PF_COLUMNS);
    expect(doc.sheets.map((s) => [s.name, s.side])).toEqual([
      ['Pro', 'aff'],
      ['Con', 'neg'],
    ]);
  });

  it('custom columns are trimmed, blanks dropped, and need at least two', () => {
    expect(columnsForFormat('custom', ' AC, NC ,, 1AR ')).toEqual(['AC', 'NC', '1AR']);
    expect(columnsForFormat('custom', 'AC')).toBeNull();
    expect(columnsForFormat('custom', Array.from({ length: 20 }, (_, i) => `S${i}`).join(','))).toHaveLength(12);
  });

  it('pasting stops at the flow\'s last column', () => {
    const doc = newFlowDoc('advantage', ['A', 'B', 'C']);
    const sheet = activeSheet(doc);
    pasteTsv(sheet, { row: 0, col: 1 }, 'one\ttwo\tthree', flowColumns(doc).length);
    expect(getCell(sheet, 0, 2)?.text).toBe('two');
    expect(getCell(sheet, 0, 3)).toBeNull();
  });

  it('a stored flow keeps its columns and drops cells past them', () => {
    const doc = newFlowDoc('advantage', ['A', 'B', 'C']);
    const raw = JSON.parse(JSON.stringify(doc)) as { sheets: { cells: Record<string, unknown> }[] };
    raw.sheets[0]!.cells['0:5'] = { text: 'past the end' };
    const back = coerceFlowDoc(raw)!;
    expect(back.columns).toEqual(['A', 'B', 'C']);
    expect(getCell(back.sheets[0]!, 0, 5)).toBeNull();
  });

  it('a PF flow round-trips through .xlsx, header and all', () => {
    const doc = newFlowDoc('advantage', PF_COLUMNS);
    setCellText(activeSheet(doc), 0, 7, 'extend the turn');
    const bytes = flowToXlsx(doc, COLORS);
    const sheet1 = strFromU8(unzipSync(bytes)['xl/worksheets/sheet1.xml']!);
    expect(sheet1).toContain('>NFF<');
    expect(sheet1).toContain('>AC<');
    const back = xlsxToFlow(bytes);
    expect(flowColumns(back)).toEqual(PF_COLUMNS);
    expect(getCell(activeSheet(back), 0, 7)?.text).toBe('extend the turn');
  });

  it('a PF spreadsheet without CardMirror\'s data still opens as PF', () => {
    const doc = newFlowDoc('advantage', PF_COLUMNS);
    setCellText(activeSheet(doc), 2, 6, 'weigh');
    const zip = unzipSync(flowToXlsx(doc, COLORS));
    // Drop the hidden data sheet's contents: what another app would leave.
    const sheets = Object.keys(zip).filter((n) => /^xl\/worksheets\/sheet\d+\.xml$/.test(n)).sort();
    const metaFile = sheets.find((n) => strFromU8(zip[n]!).includes('CardMirror flow data'))!;
    expect(metaFile).toBeTruthy();
    zip[metaFile] = new TextEncoder().encode(
      '<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>',
    );
    const back = xlsxToFlow(zipSync(zip));
    expect(flowColumns(back)).toEqual(PF_COLUMNS);
  });

  it('sharing a flow sends its columns', () => {
    const doc = newFlowDoc('advantage', PF_COLUMNS);
    const ops = diffDocs(emptyDoc(), doc, { id: 'me', c: 0 });
    const joined = emptyDoc();
    applyOps(joined, ops);
    expect(flowColumns(joined)).toEqual(PF_COLUMNS);
  });

  it('a custom flow round-trips through .xlsx without its header becoming a row', () => {
    const doc = newFlowDoc('advantage', ['Opening', 'Reply', 'Closing']);
    setCellText(activeSheet(doc), 0, 1, 'no link');
    const back = xlsxToFlow(flowToXlsx(doc, COLORS));
    expect(flowColumns(back)).toEqual(['Opening', 'Reply', 'Closing']);
    expect(getCell(activeSheet(back), 0, 1)?.text).toBe('no link');
    expect(getCell(activeSheet(back), 0, 0)).toBeNull();
  });

  describe('who speaks first in Public Forum', () => {
    const pf = () => {
      const doc = newFlowDoc('advantage', PF_COLUMNS);
      setCellText(activeSheet(doc), 0, 0, 'contention one');
      setCellText(activeSheet(doc), 3, 7, 'neg weighs');
      activeSheet(doc).arrows.push({ id: 'a', fx1: 0.06, fy1: 0.1, fx2: 0.94, fy2: 0.2 });
      return doc;
    };

    it('switching moves what is written with its speech, and back again', () => {
      const doc = pf();
      swapPfOrder(doc);
      expect(flowColumns(doc)).toEqual(PF_COLUMNS_NEG_FIRST);
      const s = activeSheet(doc);
      expect(getCell(s, 0, flowColumns(doc).indexOf('AC'))?.text).toBe('contention one');
      expect(getCell(s, 3, flowColumns(doc).indexOf('NFF'))?.text).toBe('neg weighs');
      expect(getCell(s, 0, 0)).toBeNull();
      expect(s.arrows[0]!.fx1).toBeCloseTo(0.185);
      expect(s.arrows[0]!.fx2).toBeCloseTo(0.815);
      swapPfOrder(doc);
      expect(flowColumns(doc)).toEqual(PF_COLUMNS);
      expect(activeSheet(doc).cells).toEqual(activeSheet(pf()).cells);
      expect(activeSheet(doc).arrows[0]!.fx1).toBeCloseTo(0.06);
    });

    it('every column keeps its own side, and a tab starts in its side\'s first speech', () => {
      for (const cols of [PF_COLUMNS, PF_COLUMNS_NEG_FIRST]) {
        cols.forEach((name, c) => expect(isAffColumn(c, cols)).toBe(name.startsWith('A')));
        const doc = newFlowDoc('advantage', cols);
        expect(doc.sheets.map((s) => s.name)).toEqual(['Pro', 'Con']);
        expect(cols[firstColumn(doc, 'aff')]).toBe('AC');
        expect(cols[firstColumn(doc, 'neg')]).toBe('NC');
      }
    });

    it('other flows have no order to switch', () => {
      for (const cols of [null, ['A', 'B', 'C']]) {
        const doc = newFlowDoc('advantage', cols);
        const before = JSON.stringify(doc);
        expect(pfFirstSide(doc.columns)).toBeNull();
        swapPfOrder(doc);
        expect(JSON.stringify(doc)).toBe(before);
      }
    });

    it('undo and redo switch it back and forth, keeping someone else\'s later edit', () => {
      const before = pf();
      const after = pf();
      swapPfOrder(after);
      const now = JSON.parse(JSON.stringify(after)) as typeof after;
      const acSide = flowColumns(now).indexOf('AC');
      setCellText(now.sheets[0]!, 5, acSide, 'partner');
      const undone = revertChange(now, before, after);
      expect(flowColumns(undone)).toEqual(PF_COLUMNS);
      expect(getCell(undone.sheets[0]!, 5, 0)?.text).toBe('partner');
      expect(getCell(undone.sheets[0]!, 0, 0)?.text).toBe('contention one');
      expect(flowColumns(revertChange(undone, after, before))).toEqual(PF_COLUMNS_NEG_FIRST);
    });

    it('undoing an earlier edit after someone else switched takes back the right cell', () => {
      const before = pf();
      const after = pf();
      setCellText(after.sheets[0]!, 0, 0, 'contention one, reworded');
      const now = JSON.parse(JSON.stringify(after)) as typeof after;
      swapPfOrder(now);
      const out = revertChange(now, before, after);
      expect(flowColumns(out)).toEqual(PF_COLUMNS_NEG_FIRST);
      expect(getCell(out.sheets[0]!, 0, 1)?.text).toBe('contention one');
      expect(getCell(out.sheets[0]!, 0, 0)).toBeNull();
    });

    it('is saved in the .xlsx, with or without CardMirror\'s data, and shared', () => {
      const doc = pf();
      swapPfOrder(doc);
      const bytes = flowToXlsx(doc, COLORS);
      expect(flowColumns(xlsxToFlow(bytes))).toEqual(PF_COLUMNS_NEG_FIRST);
      const zip = unzipSync(bytes);
      const metaFile = Object.keys(zip).find((n) => /sheet\d+\.xml$/.test(n) && strFromU8(zip[n]!).includes('CardMirror flow data'))!;
      zip[metaFile] = new TextEncoder().encode(
        '<?xml version="1.0"?><worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main"><sheetData/></worksheet>',
      );
      const plain = xlsxToFlow(zipSync(zip));
      expect(flowColumns(plain)).toEqual(PF_COLUMNS_NEG_FIRST);
      expect(getCell(plain.sheets[0]!, 0, 1)?.text).toBe('contention one');

      const was = pf();
      const next = JSON.parse(JSON.stringify(was)) as typeof was;
      swapPfOrder(next);
      const partner = JSON.parse(JSON.stringify(was)) as typeof was;
      applyOps(partner, diffDocs(was, next, { id: 'me', c: 0 }));
      expect(flowColumns(partner)).toEqual(PF_COLUMNS_NEG_FIRST);
      expect(partner.sheets[0]!.cells).toEqual(next.sheets[0]!.cells);
    });
  });
});
