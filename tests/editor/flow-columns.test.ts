// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { strFromU8, unzipSync, zipSync } from 'fflate';
import {
  FLOW_COLUMNS,
  PF_COLUMNS,
  activeSheet,
  coerceFlowDoc,
  columnsForFormat,
  flowColumns,
  getCell,
  newFlowDoc,
  pasteTsv,
  setCellText,
} from '../../src/editor/flow/flow-model.js';
import { flowToXlsx, xlsxToFlow } from '../../src/editor/flow/flow-xlsx.js';
import { applyOps, diffDocs, emptyDoc } from '../../src/editor/flow/flow-sync-ops.js';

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
    expect(sheet1).toContain('1st Case');
    expect(sheet1).toContain('2nd FF');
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
});
