// @vitest-environment jsdom
import { describe, expect, it } from 'vitest';
import { strFromU8, unzipSync, zipSync } from 'fflate';
import {
  coerceCell,
  deleteCells,
  deleteRows,
  insertCells,
  moveCells,
  toggleMark,
  findFreeRun,
  getCell,
  insertRows,
  newFlowDoc,
  pasteTsv,
  rangeToTsv,
  setCell,
  setCellText,
  activeSheet,
  coerceFlowDoc,
} from '../../src/editor/flow/flow-model.js';
import { planFlowSend } from '../../src/editor/flow/flow-receive.js';
import { flowToXlsx, xlsxToFlow, META_SHEET } from '../../src/editor/flow/flow-xlsx.js';
import type { ExtractedItem } from '../../src/editor/plugin-api.js';

const COLORS = { aff: '#2563eb', neg: '#16a34a' };

describe('flow model', () => {
  it('starts with the advantage or stock-issues tabs', () => {
    expect(newFlowDoc('advantage').sheets.map((s) => s.name)).toEqual([
      'Adv 1', 'Adv 2', 'Adv 3', 'Off 1', 'Off 2', 'Off 3', 'Off 4',
    ]);
    const stock = newFlowDoc('stockIssues');
    expect(stock.sheets[0]!.name).toBe('Inherency');
    expect(stock.sheets.map((s) => s.side)).toEqual(['aff', 'aff', 'aff', 'neg', 'neg', 'neg', 'neg']);
  });

  it('a style toggles off when every written cell already has it', () => {
    const sheet = activeSheet(newFlowDoc());
    setCellText(sheet, 0, 0, 'Warming');
    setCellText(sheet, 1, 0, 'Extinction');
    const range = { r1: 0, c1: 0, r2: 1, c2: 0 };
    toggleMark(sheet, range, 'dunder');
    expect(getCell(sheet, 0, 0)?.dunder).toBe(true);
    expect(getCell(sheet, 1, 0)?.dunder).toBe(true);
    toggleMark(sheet, range, 'dunder');
    expect(getCell(sheet, 0, 0)?.dunder).toBeUndefined();
  });

  it('underline and double underline exclude each other; strike stacks', () => {
    const sheet = activeSheet(newFlowDoc());
    setCellText(sheet, 0, 0, 'x');
    const r = { r1: 0, c1: 0, r2: 0, c2: 0 };
    toggleMark(sheet, r, 'underline');
    toggleMark(sheet, r, 'dunder');
    toggleMark(sheet, r, 'strike');
    expect(getCell(sheet, 0, 0)).toEqual({ text: 'x', dunder: true, strike: true });
  });

  it('inserting a cell pushes only its column down', () => {
    const sheet = activeSheet(newFlowDoc());
    setCellText(sheet, 0, 1, 'a');
    setCellText(sheet, 1, 1, 'b');
    setCellText(sheet, 1, 2, 'other column');
    insertCells(sheet, 1, 1, 1);
    expect(getCell(sheet, 1, 1)).toBeNull();
    expect(getCell(sheet, 2, 1)?.text).toBe('b');
    expect(getCell(sheet, 1, 2)?.text).toBe('other column');
    deleteCells(sheet, { r1: 1, c1: 1, r2: 1, c2: 1 });
    expect(getCell(sheet, 1, 1)?.text).toBe('b');
  });

  it('moving a cell swaps it past its neighbour', () => {
    const sheet = activeSheet(newFlowDoc());
    setCellText(sheet, 0, 0, 'first');
    setCellText(sheet, 1, 0, 'second');
    expect(moveCells(sheet, { r1: 1, c1: 0, r2: 1, c2: 0 }, -1)).toBe(true);
    expect(getCell(sheet, 0, 0)?.text).toBe('second');
    expect(getCell(sheet, 1, 0)?.text).toBe('first');
    expect(moveCells(sheet, { r1: 0, c1: 0, r2: 0, c2: 0 }, -1)).toBe(false);
  });

  it('reads cells saved with the old Verbatim styles', () => {
    expect(coerceCell({ text: 'h', style: 'hat' } as never)).toEqual({ text: 'h', dunder: true });
    expect(coerceCell({ text: 'b', style: 'block' } as never)).toEqual({ text: 'b', underline: true });
    expect(coerceCell({ text: 'p', style: 'pocket' } as never)).toEqual({ text: 'p', bold: true, dunder: true });
  });

  it('inserts and deletes rows, moving what is below', () => {
    const sheet = activeSheet(newFlowDoc());
    setCellText(sheet, 0, 1, 'a');
    setCellText(sheet, 1, 1, 'b');
    insertRows(sheet, 1, 2);
    expect(getCell(sheet, 3, 1)?.text).toBe('b');
    deleteRows(sheet, 1, 2);
    expect(getCell(sheet, 1, 1)?.text).toBe('b');
  });

  it('finds a run of empty rows that does not thread between written ones', () => {
    const sheet = activeSheet(newFlowDoc());
    setCellText(sheet, 2, 0, 'x');
    expect(findFreeRun(sheet, 0, 0, 2)).toBe(0);
    expect(findFreeRun(sheet, 0, 0, 3)).toBe(3);
  });

  it('copies and pastes as tab-separated text', () => {
    const sheet = activeSheet(newFlowDoc());
    pasteTsv(sheet, { row: 0, col: 5 }, 'a\tb\tc\nd');
    // Past the 2AR is dropped.
    expect(getCell(sheet, 0, 5)?.text).toBe('a');
    expect(getCell(sheet, 0, 6)?.text).toBe('b');
    expect(getCell(sheet, 1, 5)?.text).toBe('d');
    expect(rangeToTsv(sheet, { r1: 0, c1: 5, r2: 1, c2: 6 })).toBe('a\tb\nd\t');
  });

  it('drops junk when coercing stored data', () => {
    expect(coerceFlowDoc({ sheets: [] })).toBeNull();
    const doc = coerceFlowDoc({ sheets: [{ name: 'Off 1', cells: { '0:1': { text: 'T' }, '0:99': { text: 'no' }, bad: 1 } }] });
    expect(doc?.sheets[0]?.side).toBe('neg');
    expect(Object.keys(doc!.sheets[0]!.cells)).toEqual(['0:1']);
  });
});

const item = (kind: ExtractedItem['kind'], text: string): ExtractedItem => ({ kind, text, source: `src-${text}` });

describe('sending cards to the flow', () => {
  it('a tag and its cite share a row', () => {
    const runs = planFlowSend([item('tag', 'Warming causes extinction'), item('cite', 'Smith 24 [John; Professor]')], {
      sectionTitles: true,
    });
    expect(runs).toHaveLength(1);
    expect(runs[0]!.rows).toEqual([{ text: "Warming causes extinction — Smith '24", src: 'src-Warming causes extinction' }]);
  });

  it('hats get blank rows around them, cards under a block are indented', () => {
    const runs = planFlowSend(
      [item('hat', 'Case'), item('block', 'Solvency'), item('tag', 'Plan solves'), item('tag', 'Funding exists')],
      { sectionTitles: true },
    );
    const rows = runs[0]!.rows;
    expect(rows[0]).toMatchObject({ text: 'Case', dunder: true });
    expect(rows[1]).toBeNull();
    expect(rows[2]).toMatchObject({ text: 'Solvency', underline: true, indent: 1 });
    expect(rows[3]).toMatchObject({ text: 'Plan solves', indent: 2 });
  });

  it('a pocket picks the tab; titles off sends only the cards', () => {
    const runs = planFlowSend([item('pocket', 'Off 1'), item('block', 'Link'), item('tag', 'Plan links')], {
      sectionTitles: false,
    });
    expect(runs).toEqual([{ pocket: 'Off 1', rows: [{ text: 'Plan links', indent: 1, src: 'src-Plan links' }] }]);
  });
});

describe('flow .xlsx', () => {
  it('round-trips text, styles, sides and card links', () => {
    const doc = newFlowDoc();
    const adv = doc.sheets[0]!;
    setCell(adv, 0, 0, { text: 'Warming', dunder: true, src: 'tok1' });
    adv.arrows.push({ id: 'a1', fx1: 0.1, fy1: 0.2, fx2: 0.5, fy2: 0.6 });
    setCell(adv, 1, 0, { text: 'Tag — Smith 24', indent: 1, bold: true });
    setCellText(adv, 1, 1, 'No warming');
    const off = doc.sheets[3]!;
    setCellText(off, 0, 1, 'Spending DA');
    doc.activeSheet = off.id;

    const back = xlsxToFlow(flowToXlsx(doc, COLORS));
    expect(back.sheets.map((s) => s.name)).toEqual(doc.sheets.map((s) => s.name));
    expect(back.activeSheet).toBe(off.id);
    const a = back.sheets[0]!;
    expect(getCell(a, 0, 0)).toEqual({ text: 'Warming', dunder: true, src: 'tok1' });
    expect(a.arrows).toEqual([{ id: 'a1', fx1: 0.1, fy1: 0.2, fx2: 0.5, fy2: 0.6 }]);
    expect(getCell(a, 1, 0)).toEqual({ text: 'Tag — Smith 24', indent: 1, bold: true });
    expect(getCell(a, 1, 1)?.text).toBe('No warming');
    expect(back.sheets[3]!.side).toBe('neg');
  });

  it('writes a header row, real formatting, and a hidden data sheet', () => {
    const doc = newFlowDoc();
    setCell(doc.sheets[0]!, 0, 0, { text: 'Hat', dunder: true, strike: true });
    const zip = unzipSync(flowToXlsx(doc, COLORS));
    const sheet1 = strFromU8(zip['xl/worksheets/sheet1.xml']!);
    expect(sheet1).toContain('>1AC<');
    expect(sheet1).toContain('r="A2"');
    expect(strFromU8(zip['xl/styles.xml']!)).toContain('<u val="double"/>');
    expect(strFromU8(zip['xl/styles.xml']!)).toContain('<strike/>');
    const wb = strFromU8(zip['xl/workbook.xml']!);
    expect(wb).toMatch(new RegExp(`name="${META_SHEET}"[^>]*state="hidden"`));
  });

  it('a cell edited outside CardMirror keeps its new text and loses only its link', () => {
    const doc = newFlowDoc();
    setCell(doc.sheets[0]!, 0, 0, { text: 'Original', bold: true, src: 'tok' });
    const zip = unzipSync(flowToXlsx(doc, COLORS));
    const path = 'xl/worksheets/sheet1.xml';
    const edited = strFromU8(zip[path]!).replace('>Original<', '>Edited in Excel<');
    zip[path] = new TextEncoder().encode(edited);
    const back = xlsxToFlow(zipSync(zip));
    const cell = getCell(back.sheets[0]!, 0, 0)!;
    expect(cell.text).toBe('Edited in Excel');
    expect(cell.src).toBeUndefined();
    // Excel's own bold still reads back.
    expect(cell.bold).toBe(true);
  });

  it('opens a plain spreadsheet with no CardMirror data', () => {
    const doc = newFlowDoc();
    setCellText(doc.sheets[0]!, 0, 2, 'Perm');
    const zip = unzipSync(flowToXlsx(doc, COLORS));
    // Drop the hidden sheet as another app might.
    const wb = strFromU8(zip['xl/workbook.xml']!).replace(/<sheet name="_cardmirror"[^>]*\/>/, '');
    zip['xl/workbook.xml'] = new TextEncoder().encode(wb);
    const back = xlsxToFlow(zipSync(zip));
    expect(back.sheets).toHaveLength(7);
    expect(getCell(back.sheets[0]!, 0, 2)?.text).toBe('Perm');
  });
});

describe('which spreadsheets are flows', () => {
  const drop = (bytes: Uint8Array, edit: (wb: string) => string): Uint8Array => {
    const zip = unzipSync(bytes);
    zip['xl/workbook.xml'] = new TextEncoder().encode(edit(strFromU8(zip['xl/workbook.xml']!)));
    return zipSync(zip);
  };
  const noMeta = (wb: string) => wb.replace(/<sheet name="_cardmirror"[^>]*\/>/, '');

  it('needs two tabs and the speech columns; CardMirror ones rank higher', async () => {
    const { classifyFlowBytes } = await import('../../apps/desktop/src/flow-classify.js');
    // Headers alone are enough: nothing has to be written yet.
    const cm = flowToXlsx(newFlowDoc(), COLORS);
    expect(classifyFlowBytes(cm)).toBe(2);
    expect(classifyFlowBytes(drop(cm, noMeta))).toBe(1);
    // One tab isn't a flow, CardMirror's included (its hidden sheet isn't a tab).
    const one = newFlowDoc();
    one.sheets = [one.sheets[0]!];
    expect(classifyFlowBytes(flowToXlsx(one, COLORS))).toBe(0);
    expect(classifyFlowBytes(new Uint8Array([1, 2, 3]))).toBe(0);
  });

  it('needs every aff speech, 1NC and 2NR, but not the neg block', async () => {
    const { classifyFlowBytes } = await import('../../apps/desktop/src/flow-classify.js');
    const cm = flowToXlsx(newFlowDoc(), COLORS);
    const rename = (from: string): Uint8Array => {
      const zip = unzipSync(cm);
      for (const k of Object.keys(zip)) {
        if (!k.startsWith('xl/worksheets/')) continue;
        zip[k] = new TextEncoder().encode(strFromU8(zip[k]!).replace(`>${from}<`, '>Notes<'));
      }
      return zipSync(zip);
    };
    expect(classifyFlowBytes(rename('2NC/1NR'))).toBe(2);
    expect(classifyFlowBytes(rename('2AR'))).toBe(0);
    expect(classifyFlowBytes(rename('1NC'))).toBe(0);
  });
});

describe('isCardMirrorXlsx', () => {
  it('tells CardMirror flows from other spreadsheets', async () => {
    const { isCardMirrorXlsx } = await import('../../src/editor/flow/flow-xlsx.js');
    const bytes = flowToXlsx(newFlowDoc(), COLORS);
    expect(isCardMirrorXlsx(bytes)).toBe(true);
    const z = unzipSync(bytes);
    z['xl/workbook.xml'] = new TextEncoder().encode(
      strFromU8(z['xl/workbook.xml']!).replace(/<sheet name="_cardmirror"[^>]*\/>/, ''),
    );
    expect(isCardMirrorXlsx(zipSync(z))).toBe(false);
  });
});

describe('guessing a tab side from its name', () => {
  it('neg positions anywhere in the name', async () => {
    const { guessSide } = await import('../../src/editor/flow/flow-model.js');
    for (const n of ['Off 1', 'Stocks DA', 'Pharma CP', 'Cap K', 'T - Subsets', 'Spending Disad']) expect(guessSide(n)).toBe('neg');
    for (const n of ['Adv 1', 'Ineq Adv', 'Harms', 'Case', 'Tax Advantage']) expect(guessSide(n)).toBe('aff');
  });
});

describe('find in the flow', () => {
  it('searches every tab, reading across then down, with case and whole-word', async () => {
    const { findInFlow } = await import('../../src/editor/flow/flow-find.js');
    const doc = newFlowDoc();
    setCellText(doc.sheets[0]!, 3, 0, 'Nuke war');
    setCellText(doc.sheets[0]!, 0, 2, 'warming');
    setCellText(doc.sheets[1]!, 0, 0, 'WAR good');
    const at = (matchCase: boolean, wholeWord: boolean) =>
      findInFlow(doc, 'war', { matchCase, wholeWord }).map((m) => m.text);
    expect(at(false, false)).toEqual(['warming', 'Nuke war', 'WAR good']);
    expect(at(true, false)).toEqual(['warming', 'Nuke war']);
    expect(at(false, true)).toEqual(['Nuke war', 'WAR good']);
    expect(findInFlow(doc, '', { matchCase: false, wholeWord: false })).toEqual([]);
  });
});
