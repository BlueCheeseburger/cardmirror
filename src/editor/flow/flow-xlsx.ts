/**
 * Flows save as .xlsx, so a flow opens in Excel or Google Sheets for anyone
 * without CardMirror.
 *
 * Each tab is a worksheet: row 1 names the speeches, then the flow's rows.
 * Formatting Excel can show (bold, italic, underline, double underline,
 * indent, the aff/neg column colors) is written as real cell formatting.
 * What it can't (which style a cell has, the link back to its card, a tab's
 * side) rides in a hidden `_cardmirror` sheet as JSON. On open, that data is
 * applied only to cells whose text still matches, so a round trip through
 * Excel or Sheets keeps every word but may lose styles and jump-backs on
 * cells edited there (agreed with the user, 2026-12-10).
 *
 * Hand-written OOXML over fflate (already a dependency): the SheetJS build
 * Policy Flow used can't write cell formatting.
 */

import { strFromU8, strToU8, unzipSync, zipSync } from 'fflate';
import {
  DEFAULT_ROWS,
  FLOW_COLUMNS,
  MAX_COLUMNS,
  MAX_ROWS,
  PF_COLUMNS,
  PF_COLUMNS_NEG_FIRST,
  coerceArrows,
  coerceCell,
  coerceFlowDoc,
  flowColumns,
  guessSide,
  isAffColumn,
  makeSheet,
  parseCellKey,
  setCell,
  type FlowCell,
  type FlowArrow,
  type FlowDoc,
  type FlowSheet,
} from './flow-model.js';

export const META_SHEET = '_cardmirror';
const META_CHUNK = 30000; // Excel's cell limit is 32,767 characters.

export interface XlsxColors {
  aff: string;
  neg: string;
}

function esc(s: string): string {
  return s
    .replace(/&/g, '&amp;')
    .replace(/</g, '&lt;')
    .replace(/>/g, '&gt;')
    .replace(/"/g, '&quot;')
    // Characters XML 1.0 forbids outright.
    .replace(/[\u0000-\u0008\u000B\u000C\u000E-\u001F]/g, '');
}

function colLetter(col: number): string {
  let n = col + 1;
  let s = '';
  while (n > 0) {
    const m = (n - 1) % 26;
    s = String.fromCharCode(65 + m) + s;
    n = Math.floor((n - 1) / 26);
  }
  return s;
}

function colIndex(letters: string): number {
  let n = 0;
  for (const ch of letters.toUpperCase()) n = n * 26 + (ch.charCodeAt(0) - 64);
  return n - 1;
}

function argb(hex: string): string {
  const m = /^#?([0-9a-f]{6})$/i.exec(hex.trim());
  return `FF${(m ? m[1]! : '000000').toUpperCase()}`;
}

/** A color washed toward white: `amount` of the color, the rest white. */
function tint(hex: string, amount: number): string {
  const n = parseInt(argb(hex).slice(2), 16);
  const mix = (v: number) => Math.round(255 - (255 - v) * amount).toString(16).padStart(2, '0');
  return `FF${mix(n >> 16)}${mix((n >> 8) & 255)}${mix(n & 255)}`.toUpperCase();
}

/** Excel sheet names: ≤31 chars, none of []:*?/\, unique case-insensitively. */
function excelSheetNames(names: string[]): string[] {
  const used = new Set<string>([META_SHEET.toLowerCase()]);
  return names.map((raw) => {
    let base = raw.replace(/[[\]:*?/\\]/g, ' ').replace(/^'+|'+$/g, '').trim() || 'Sheet';
    base = base.slice(0, 31);
    let name = base;
    for (let i = 2; used.has(name.toLowerCase()); i++) {
      const suffix = ` (${i})`;
      name = base.slice(0, 31 - suffix.length) + suffix;
    }
    used.add(name.toLowerCase());
    return name;
  });
}

interface FontKey {
  b: boolean;
  i: boolean;
  u: '' | 'single' | 'double';
  s: boolean;
  sz: number;
  color: string;
}

class StyleTable {
  private fonts: FontKey[] = [{ b: false, i: false, u: '', s: false, sz: 11, color: 'FF000000' }];
  private xfs: { font: number; indent: number; fill: number; center: boolean }[] = [{ font: 0, indent: 0, fill: 0, center: false }];
  /** Solid fills after the two Excel requires (none, gray125). */
  private fills: string[] = [];

  private fillId(color: string): number {
    if (!color) return 0;
    let i = this.fills.indexOf(color);
    if (i < 0) i = this.fills.push(color) - 1;
    return i + 2;
  }

  private fontId(f: FontKey): number {
    const i = this.fonts.findIndex(
      (x) => x.b === f.b && x.i === f.i && x.u === f.u && x.s === f.s && x.sz === f.sz && x.color === f.color,
    );
    if (i >= 0) return i;
    this.fonts.push(f);
    return this.fonts.length - 1;
  }

  xf(f: FontKey, indent: number, fillColor = '', center = false): number {
    const font = this.fontId(f);
    const fill = this.fillId(fillColor);
    const i = this.xfs.findIndex((x) => x.font === font && x.indent === indent && x.fill === fill && x.center === center);
    if (i >= 0) return i;
    this.xfs.push({ font, indent, fill, center });
    return this.xfs.length - 1;
  }

  xml(): string {
    const fonts = this.fonts
      .map(
        (f) =>
          `<font>${f.b ? '<b/>' : ''}${f.i ? '<i/>' : ''}${f.s ? '<strike/>' : ''}${f.u === 'double' ? '<u val="double"/>' : f.u ? '<u/>' : ''}` +
          `<sz val="${f.sz}"/><color rgb="${f.color}"/><name val="Calibri"/><family val="2"/></font>`,
      )
      .join('');
    const xfs = this.xfs
      .map(
        (x, i) =>
          `<xf numFmtId="0" fontId="${x.font}" fillId="${x.fill}" borderId="0" xfId="0"${i ? ' applyFont="1" applyAlignment="1"' : ''}${x.fill ? ' applyFill="1"' : ''}>` +
          `<alignment vertical="top" wrapText="1"${x.center ? ' horizontal="center"' : ''}${x.indent ? ` indent="${x.indent}"` : ''}/></xf>`,
      )
      .join('');
    return (
      '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
      '<styleSheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">' +
      `<fonts count="${this.fonts.length}">${fonts}</fonts>` +
      `<fills count="${this.fills.length + 2}"><fill><patternFill patternType="none"/></fill><fill><patternFill patternType="gray125"/></fill>` +
      this.fills.map((c) => `<fill><patternFill patternType="solid"><fgColor rgb="${c}"/><bgColor indexed="64"/></patternFill></fill>`).join('') +
      '</fills>' +
      '<borders count="1"><border><left/><right/><top/><bottom/><diagonal/></border></borders>' +
      '<cellStyleXfs count="1"><xf numFmtId="0" fontId="0" fillId="0" borderId="0"/></cellStyleXfs>' +
      `<cellXfs count="${this.xfs.length}">${xfs}</cellXfs>` +
      '<cellStyles count="1"><cellStyle name="Normal" xfId="0" builtinId="0"/></cellStyles>' +
      '</styleSheet>'
    );
  }
}

function fontFor(cell: FlowCell, color: string): FontKey {
  return {
    b: !!cell.bold,
    i: !!cell.italic,
    u: cell.dunder ? 'double' : cell.underline ? 'single' : '',
    s: !!cell.strike,
    sz: 11,
    color,
  };
}

function inlineCell(ref: string, text: string, xf: number): string {
  return `<c r="${ref}" t="inlineStr"${xf ? ` s="${xf}"` : ''}><is><t xml:space="preserve">${esc(text)}</t></is></c>`;
}

function sheetXml(sheet: FlowSheet, columns: readonly string[], styles: StyleTable, colors: XlsxColors): string {
  // Each column is tinted its side's color; the text stays black.
  const sideOf = (c: number) => (isAffColumn(c, columns) ? colors.aff : colors.neg);
  const black = 'FF000000';
  const colStyle = (c: number) =>
    styles.xf({ b: false, i: false, u: '', s: false, sz: 11, color: black }, 0, tint(sideOf(c), 0.14));
  const rows: string[] = [];
  const header = columns.map((name, c) =>
    inlineCell(`${colLetter(c)}1`, name, styles.xf({ b: true, i: false, u: '', s: false, sz: 11, color: black }, 0, tint(sideOf(c), 0.32), true)),
  ).join('');
  rows.push(`<row r="1">${header}</row>`);
  const byRow = new Map<number, [number, FlowCell][]>();
  for (const [k, cell] of Object.entries(sheet.cells)) {
    const p = parseCellKey(k);
    if (!p || !cell.text) continue;
    const list = byRow.get(p.row) ?? [];
    list.push([p.col, cell]);
    byRow.set(p.row, list);
  }
  for (const r of [...byRow.keys()].sort((a, b) => a - b)) {
    const excelRow = r + 2;
    const cells = byRow
      .get(r)!
      .sort((a, b) => a[0] - b[0])
      .map(([c, cell]) =>
        inlineCell(`${colLetter(c)}${excelRow}`, cell.text, styles.xf(fontFor(cell, black), cell.indent ?? 0, tint(sideOf(c), 0.14))),
      )
      .join('');
    rows.push(`<row r="${excelRow}">${cells}</row>`);
  }
  return (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">' +
    '<sheetViews><sheetView workbookViewId="0"><pane ySplit="1" topLeftCell="A2" activePane="bottomLeft" state="frozen"/></sheetView></sheetViews>' +
    '<sheetFormatPr defaultRowHeight="15"/>' +
    `<cols>${columns.map((_, c) => `<col min="${c + 1}" max="${c + 1}" width="32" customWidth="1" style="${colStyle(c)}"/>`).join('')}</cols>` +
    `<sheetData>${rows.join('')}</sheetData>` +
    '</worksheet>'
  );
}

interface MetaSheet {
  name: string;
  id: string;
  side: 'aff' | 'neg';
  rows: number;
  cells: Record<string, FlowCell>;
  arrows?: FlowArrow[];
}
interface Meta {
  app: 'cardmirror-flow';
  v: 1;
  activeSheet: string;
  sheets: MetaSheet[];
  /** The speech columns, when not policy's. */
  columns?: string[];
}

function metaSheetXml(json: string): string {
  const rows: string[] = [
    `<row r="1">${inlineCell('A1', 'CardMirror flow data (styles and card links). Editing it can break them.', 0)}</row>`,
  ];
  for (let i = 0, r = 2; i < json.length; i += META_CHUNK, r++) {
    rows.push(`<row r="${r}">${inlineCell(`A${r}`, json.slice(i, i + META_CHUNK), 0)}</row>`);
  }
  return (
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
    '<worksheet xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main">' +
    `<sheetData>${rows.join('')}</sheetData></worksheet>`
  );
}

export function flowToXlsx(doc: FlowDoc, colors: XlsxColors): Uint8Array {
  const styles = new StyleTable();
  const names = excelSheetNames(doc.sheets.map((s) => s.name));
  const meta: Meta = {
    app: 'cardmirror-flow',
    v: 1,
    activeSheet: doc.activeSheet,
    sheets: doc.sheets.map((s, i) => ({ name: names[i]!, id: s.id, side: s.side, rows: s.rows, cells: s.cells, arrows: s.arrows })),
    ...(doc.columns ? { columns: doc.columns } : {}),
  };
  const columns = flowColumns(doc);
  const files: Record<string, Uint8Array> = {};
  const sheetEntries: string[] = [];
  const relEntries: string[] = [];
  const overrides: string[] = [];
  const all = [...doc.sheets.map((s, i) => ({ name: names[i]!, xml: sheetXml(s, columns, styles, colors), hidden: false }))];
  all.push({ name: META_SHEET, xml: metaSheetXml(JSON.stringify(meta)), hidden: true });
  const activeIdx = Math.max(0, doc.sheets.findIndex((s) => s.id === doc.activeSheet));
  all.forEach((s, i) => {
    const n = i + 1;
    files[`xl/worksheets/sheet${n}.xml`] = strToU8(s.xml);
    sheetEntries.push(
      `<sheet name="${esc(s.name)}" sheetId="${n}"${s.hidden ? ' state="hidden"' : ''} r:id="rId${n}"/>`,
    );
    relEntries.push(
      `<Relationship Id="rId${n}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/worksheet" Target="worksheets/sheet${n}.xml"/>`,
    );
    overrides.push(
      `<Override PartName="/xl/worksheets/sheet${n}.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.worksheet+xml"/>`,
    );
  });
  const stylesRel = all.length + 1;
  relEntries.push(
    `<Relationship Id="rId${stylesRel}" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/styles" Target="styles.xml"/>`,
  );
  files['[Content_Types].xml'] = strToU8(
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
      '<Types xmlns="http://schemas.openxmlformats.org/package/2006/content-types">' +
      '<Default Extension="rels" ContentType="application/vnd.openxmlformats-package.relationships+xml"/>' +
      '<Default Extension="xml" ContentType="application/xml"/>' +
      '<Override PartName="/xl/workbook.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.sheet.main+xml"/>' +
      '<Override PartName="/xl/styles.xml" ContentType="application/vnd.openxmlformats-officedocument.spreadsheetml.styles+xml"/>' +
      overrides.join('') +
      '</Types>',
  );
  files['_rels/.rels'] = strToU8(
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
      '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">' +
      '<Relationship Id="rId1" Type="http://schemas.openxmlformats.org/officeDocument/2006/relationships/officeDocument" Target="xl/workbook.xml"/>' +
      '</Relationships>',
  );
  files['xl/workbook.xml'] = strToU8(
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
      '<workbook xmlns="http://schemas.openxmlformats.org/spreadsheetml/2006/main" xmlns:r="http://schemas.openxmlformats.org/officeDocument/2006/relationships">' +
      `<bookViews><workbookView activeTab="${activeIdx}"/></bookViews>` +
      `<sheets>${sheetEntries.join('')}</sheets></workbook>`,
  );
  files['xl/_rels/workbook.xml.rels'] = strToU8(
    '<?xml version="1.0" encoding="UTF-8" standalone="yes"?>' +
      '<Relationships xmlns="http://schemas.openxmlformats.org/package/2006/relationships">' +
      relEntries.join('') +
      '</Relationships>',
  );
  files['xl/styles.xml'] = strToU8(styles.xml());
  return zipSync(files, { level: 6 });
}

// ── Reading ────────────────────────────────────────────────────────────────

function parseXml(bytes: Uint8Array | undefined): Document | null {
  if (!bytes) return null;
  const doc = new DOMParser().parseFromString(strFromU8(bytes), 'application/xml');
  if (doc.getElementsByTagName('parsererror').length > 0) return null;
  return doc;
}

/** Elements by local name, ignoring namespace prefixes (Excel writes none,
 *  other writers write `x:`). */
function byLocal(root: Document | Element, name: string): Element[] {
  return Array.from(root.getElementsByTagName('*')).filter((e) => e.localName === name);
}

function textOf(el: Element): string {
  // Rich text: concatenate every <t>, skipping phonetic runs (<rPh>).
  const ts = byLocal(el, 't').filter((t) => t.parentElement?.localName !== 'rPh');
  if (ts.length === 0 && el.localName === 't') return el.textContent ?? '';
  return ts.map((t) => t.textContent ?? '').join('');
}

interface XfFormat {
  bold: boolean;
  italic: boolean;
  strike: boolean;
  underline: '' | 'single' | 'double';
  indent: number;
}

function readStyles(doc: Document | null): XfFormat[] {
  if (!doc) return [];
  const fonts = byLocal(doc, 'fonts')[0];
  const fontList = fonts ? Array.from(fonts.children).filter((e) => e.localName === 'font') : [];
  const fontFmt = fontList.map((f) => {
    const u = Array.from(f.children).find((e) => e.localName === 'u');
    const uv = u?.getAttribute('val') ?? (u ? 'single' : '');
    return {
      bold: Array.from(f.children).some((e) => e.localName === 'b' && e.getAttribute('val') !== '0'),
      italic: Array.from(f.children).some((e) => e.localName === 'i' && e.getAttribute('val') !== '0'),
      strike: Array.from(f.children).some((e) => e.localName === 'strike' && e.getAttribute('val') !== '0'),
      underline: (uv === 'double' || uv === 'doubleAccounting' ? 'double' : uv && uv !== 'none' ? 'single' : '') as XfFormat['underline'],
    };
  });
  const cellXfs = byLocal(doc, 'cellXfs')[0];
  if (!cellXfs) return [];
  return Array.from(cellXfs.children)
    .filter((e) => e.localName === 'xf')
    .map((xf) => {
      const f = fontFmt[Number(xf.getAttribute('fontId') ?? 0)] ?? { bold: false, italic: false, strike: false, underline: '' as const };
      const align = Array.from(xf.children).find((e) => e.localName === 'alignment');
      return { ...f, indent: Math.min(3, Number(align?.getAttribute('indent') ?? 0) || 0) };
    });
}

export class FlowXlsxError extends Error {}

export function xlsxToFlow(bytes: Uint8Array): FlowDoc {
  let zip: Record<string, Uint8Array>;
  try {
    zip = unzipSync(bytes);
  } catch {
    throw new FlowXlsxError('This file isn’t an .xlsx spreadsheet.');
  }
  const workbook = parseXml(zip['xl/workbook.xml']);
  if (!workbook) throw new FlowXlsxError('This spreadsheet has no workbook in it.');
  const rels = parseXml(zip['xl/_rels/workbook.xml.rels']);
  const targets = new Map<string, string>();
  for (const r of rels ? byLocal(rels, 'Relationship') : []) {
    const t = r.getAttribute('Target') ?? '';
    targets.set(r.getAttribute('Id') ?? '', t.startsWith('/') ? t.slice(1) : `xl/${t.replace(/^\.\//, '')}`);
  }
  const shared = parseXml(zip['xl/sharedStrings.xml']);
  const strings = shared ? byLocal(shared, 'si').map(textOf) : [];
  const xfs = readStyles(parseXml(zip['xl/styles.xml']));

  const sheets: FlowSheet[] = [];
  /** Each flow sheet's header row, for a spreadsheet with no CardMirror data. */
  const sheetHeaders: string[][] = [];
  let meta: Meta | null = null;
  // CardMirror's own data first: it says what the columns are called.
  const listed = byLocal(workbook, 'sheet');
  const isMeta = (s: Element): boolean => s.getAttribute('name') === META_SHEET;
  for (const s of [...listed.filter(isMeta), ...listed.filter((x) => !isMeta(x))]) {
    const name = s.getAttribute('name') ?? 'Sheet';
    const rid =
      s.getAttribute('r:id') ??
      Array.from(s.attributes).find((a) => a.localName === 'id')?.value ??
      '';
    const xml = parseXml(zip[targets.get(rid) ?? '']);
    if (!xml) continue;
    const cells: { row: number; col: number; text: string; fmt: XfFormat | null }[] = [];
    for (const c of byLocal(xml, 'c')) {
      const m = /^([A-Z]+)(\d+)$/i.exec(c.getAttribute('r') ?? '');
      if (!m) continue;
      const t = c.getAttribute('t');
      const v = Array.from(c.children).find((e) => e.localName === 'v');
      const is = Array.from(c.children).find((e) => e.localName === 'is');
      let text = '';
      if (t === 's') text = strings[Number(v?.textContent ?? -1)] ?? '';
      else if (t === 'inlineStr') text = is ? textOf(is) : '';
      else if (t === 'b') text = v?.textContent === '1' ? 'TRUE' : 'FALSE';
      else text = v?.textContent ?? '';
      if (!text) continue;
      const sIdx = c.getAttribute('s');
      cells.push({
        row: Number(m[2]) - 1,
        col: colIndex(m[1]!),
        text,
        fmt: sIdx !== null ? (xfs[Number(sIdx)] ?? null) : null,
      });
    }
    if (name === META_SHEET) {
      const json = cells
        .filter((c) => c.col === 0 && c.row >= 1)
        .sort((a, b) => a.row - b.row)
        .map((c) => c.text)
        .join('');
      try {
        const parsed = JSON.parse(json) as Meta;
        if (parsed && parsed.app === 'cardmirror-flow') meta = parsed;
      } catch {
        /* edited or truncated: open the plain text */
      }
      continue;
    }
    // Row 1 is the speech header when it names one of the flow's own columns
    // in its place, one of policy's speeches, or all of Public Forum's (AS
    // or AR alone could be anything). Columns past
    // the last speech are trimmed once the flow's own are known
    // (coerceFlowDoc).
    const top = cells.filter((c) => c.row === 0).sort((a, b) => a.col - b.col).map((c) => c.text.trim());
    const speeches = new Set(FLOW_COLUMNS.map((n) => n.toLowerCase()));
    const own = meta?.columns;
    const hasHeader =
      (!!own && cells.some((c) => c.row === 0 && c.text.trim() === own[c.col])) ||
      top.some((n) => speeches.has(n.toLowerCase())) || !!pfHeader([top]);
    if (hasHeader) sheetHeaders.push(top);
    const sheet = makeSheet(name, guessSide(name));
    for (const c of cells) {
      const row = hasHeader ? c.row - 1 : c.row;
      if (row < 0 || row >= MAX_ROWS || c.col >= MAX_COLUMNS) continue;
      const cell: FlowCell = { text: c.text };
      if (c.fmt) {
        // Without CardMirror's data, read Excel's own formatting back.
        if (c.fmt.underline === 'double') cell.dunder = true;
        else if (c.fmt.underline === 'single') cell.underline = true;
        if (c.fmt.bold) cell.bold = true;
        if (c.fmt.italic) cell.italic = true;
        if (c.fmt.strike) cell.strike = true;
        if (c.fmt.indent) cell.indent = c.fmt.indent;
      }
      setCell(sheet, row, c.col, cell);
    }
    sheet.rows = Math.max(DEFAULT_ROWS, sheet.rows);
    sheets.push(sheet);
  }
  if (sheets.length === 0) throw new FlowXlsxError('This spreadsheet has no sheets to flow on.');
  let active = sheets[0]!.id;
  if (meta) {
    for (const sheet of sheets) {
      const m = meta.sheets.find((x) => x.name === sheet.name);
      if (!m) continue;
      if (m.side === 'aff' || m.side === 'neg') sheet.side = m.side;
      if (typeof m.id === 'string' && m.id) {
        if (m.id === meta.activeSheet) active = m.id;
        sheet.id = m.id;
      }
      if (typeof m.rows === 'number') sheet.rows = Math.min(MAX_ROWS, Math.max(sheet.rows, m.rows));
      sheet.arrows = coerceArrows(m.arrows);
      for (const [k, saved] of Object.entries(m.cells ?? {})) {
        const here = sheet.cells[k];
        // Only where the text is still what CardMirror wrote: a cell
        // rewritten in Excel keeps Excel's version and loses the link.
        const pos = parseCellKey(k);
        if (!pos || !here || !saved || here.text !== saved.text) continue;
        setCell(sheet, pos.row, pos.col, coerceCell({ ...saved, text: here.text }));
      }
    }
  }
  const out = coerceFlowDoc({ sheets, activeSheet: active, columns: meta?.columns ?? pfHeader(sheetHeaders) });
  if (!out) throw new FlowXlsxError('This spreadsheet has no sheets to flow on.');
  return out;
}

/** Public Forum's columns when a spreadsheet's first header row names
 *  exactly its speeches (a PF flow saved without CardMirror's data). */
function pfHeader(headers: string[][]): string[] | undefined {
  const first = headers[0];
  if (!first) return undefined;
  const norm = (a: readonly string[]) => a.map((n) => n.toLowerCase()).join('|');
  const found = [PF_COLUMNS, PF_COLUMNS_NEG_FIRST].find((c) => norm(first) === norm(c));
  return found && [...found];
}

/** Was this .xlsx saved by CardMirror (it carries the hidden data sheet)?
 *  Saving over a spreadsheet another app made rewrites it in CardMirror's
 *  shape, so the dock asks first and leaves autosave off for those. */
export function isCardMirrorXlsx(bytes: Uint8Array): boolean {
  try {
    const zip = unzipSync(bytes, { filter: (f) => f.name === 'xl/workbook.xml' });
    const wb = zip['xl/workbook.xml'];
    return !!wb && new RegExp(`<(?:\\w+:)?sheet\\b[^>]*\\bname="${META_SHEET}"`).test(strFromU8(wb));
  } catch {
    return false;
  }
}
