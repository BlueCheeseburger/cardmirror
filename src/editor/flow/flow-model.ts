/**
 * The flow: a policy-debate flow sheet that lives in a dock at the bottom of
 * the window (flow-dock.ts) and saves as an .xlsx file (flow-xlsx.ts).
 *
 * This module is the data model and the pure edits on it — no DOM — so the
 * grid, the xlsx reader/writer and the speech-doc sends all share one shape
 * and the edits can be unit-tested.
 *
 * A flow is a list of sheets ("tabs": Adv 1, Off 1, …). Every sheet has the
 * same speech columns (`flowColumns(doc)`: policy's seven unless the flow
 * was started in another format) and a growable number of rows. Cells are
 * sparse: only written cells are stored, keyed `row:col`.
 */

/** Policy's speech columns, left to right: every flow's unless it carries
 *  its own (`FlowDoc.columns`). */
export const FLOW_COLUMNS: readonly string[] = ['1AC', '1NC', '2AC', '2NC/1NR', '1AR', '2NR', '2AR'];

/** Public Forum's speeches in speaking order when aff speaks first. */
export const PF_COLUMNS: readonly string[] = ['AC', 'NC', 'AR', 'NR', 'AS', 'NS', 'AFF', 'NFF'];
/** The same when neg speaks first. */
export const PF_COLUMNS_NEG_FIRST: readonly string[] = ['NC', 'AC', 'NR', 'AR', 'NS', 'AS', 'NFF', 'AFF'];

/** Who speaks first in a Public Forum flow with these columns; null when they
 *  aren't Public Forum's. */
export function pfFirstSide(columns: readonly string[] | null | undefined): FlowSide | null {
  const is = (c: readonly string[]): boolean => columns?.length === c.length && c.every((n, i) => n === columns[i]);
  return is(PF_COLUMNS) ? 'aff' : is(PF_COLUMNS_NEG_FIRST) ? 'neg' : null;
}

/** Tabs a new Public Forum flow starts with. */
export const SHEETS_PF = ['Pro', 'Con'];

/** Fewest and most speech columns a flow can have. */
export const MIN_COLUMNS = 2;
export const MAX_COLUMNS = 12;

/** Which speeches a new flow gets (Settings → Flow → Other debate formats). */
export type FlowFormat = 'policy' | 'pf' | 'custom';

/** Clean a list of column names: trimmed, blanks dropped, each at most 24
 *  characters, at most MAX_COLUMNS. Null when fewer than MIN_COLUMNS are left. */
export function cleanColumns(raw: unknown): string[] | null {
  if (!Array.isArray(raw)) return null;
  const out = raw
    .filter((n): n is string => typeof n === 'string')
    .map((n) => n.trim().slice(0, 24))
    .filter((n) => n.length > 0)
    .slice(0, MAX_COLUMNS);
  return out.length >= MIN_COLUMNS ? out : null;
}

/** The column names a format gives a new flow; null means policy's. `custom`
 *  is a comma-separated list. */
export function columnsForFormat(format: FlowFormat, custom: string): string[] | null {
  if (format === 'pf') return [...PF_COLUMNS];
  if (format === 'custom') return cleanColumns(custom.split(','));
  return null;
}

/** A flow's speech columns. */
export function flowColumns(doc: FlowDoc | null | undefined): readonly string[] {
  return doc?.columns && doc.columns.length >= MIN_COLUMNS ? doc.columns : FLOW_COLUMNS;
}

/** Aff speeches sit in the even columns (1AC, 2AC, 1AR, 2AR); in a custom
 *  format the first speaker's, and in a neg-first PF flow the odd ones. */
export function isAffColumn(col: number, columns: readonly string[]): boolean {
  return (col % 2 === 0) !== (pfFirstSide(columns) === 'neg');
}

/** The column a tab starts in: its side's first speech. */
export function firstColumn(doc: FlowDoc, side: FlowSide): number {
  return isAffColumn(0, flowColumns(doc)) === (side === 'aff') ? 0 : 1;
}

/** Where a column goes when a PF flow's speaking order is switched: each pair
 *  of speeches trades places. */
export function swapPfColumn(col: number): number {
  return col ^ 1;
}

/** Switch who speaks first in a Public Forum flow. What is written moves with
 *  its speech, and so do arrow ends. `gutter`: the share of the grid's width
 *  the row numbers take (arrow ends are fractions of that width). Mutates
 *  `doc`; does nothing to a flow that isn't PF. */
export function swapPfOrder(doc: FlowDoc, gutter = 0): void {
  const first = pfFirstSide(doc.columns);
  if (!first) return;
  const columns = first === 'aff' ? PF_COLUMNS_NEG_FIRST : PF_COLUMNS;
  doc.columns = [...columns];
  const width = (1 - gutter) / columns.length;
  const swapX = (fx: number): number => {
    const col = Math.floor((fx - gutter) / width);
    if (col < 0 || col >= columns.length) return fx;
    return Math.min(1, Math.max(0, fx + (swapPfColumn(col) - col) * width));
  };
  for (const sheet of doc.sheets) {
    const cells: Record<string, FlowCell> = {};
    for (const [k, cell] of Object.entries(sheet.cells)) {
      const p = parseCellKey(k);
      if (p) cells[cellKey(p.row, swapPfColumn(p.col))] = cell;
    }
    sheet.cells = cells;
    for (const a of sheet.arrows) {
      a.fx1 = swapX(a.fx1);
      a.fx2 = swapX(a.fx2);
    }
  }
}

export const DEFAULT_ROWS = 100;
/** The most rows a tab has. */
export const MAX_ROWS = 999;

export const SHEETS_ADVANTAGE = ['Adv 1', 'Adv 2', 'Adv 3', 'Off 1', 'Off 2', 'Off 3', 'Off 4'];
export const SHEETS_STOCK_ISSUES = ['Inherency', 'Harms', 'Solvency', 'Off 1', 'Off 2', 'Off 3', 'Off 4'];

/** A cell's text styles: Policy Flow's five. While the flow has focus they
 *  take the place of the ribbon's Verbatim styles. A sent hat comes in double
 *  underlined, a block underlined. Whole-cell, not per word. */
export type FlowMark = 'bold' | 'italic' | 'underline' | 'dunder' | 'strike';
export const FLOW_MARKS: readonly FlowMark[] = ['bold', 'italic', 'underline', 'dunder', 'strike'];

export interface FlowCell {
  text: string;
  bold?: boolean;
  italic?: boolean;
  underline?: boolean;
  /** Double underline. */
  dunder?: boolean;
  strike?: boolean;
  /** Indent level, 0–3. Cards sent under a block come in at 1. */
  indent?: number;
  /** Provenance token of the card this row was sent from (plugin-source-token.ts),
   *  for right-click → jump back. Only meaningful inside CardMirror. */
  src?: string;
}

export type FlowSide = 'aff' | 'neg';

/** A hand-drawn arrow. Its ends are fractions of the grid's size, not cells
 *  (Policy Flow's free arrows): the line stays where it was drawn relative to
 *  the flow when the dock is resized, and never snaps to a cell. */
export interface FlowArrow {
  id: string;
  fx1: number;
  fy1: number;
  fx2: number;
  fy2: number;
}

export interface FlowSheet {
  id: string;
  name: string;
  /** Which side's argument this tab is. Neg tabs start in the 1NC, so their
   *  1AC column is dimmed. */
  side: FlowSide;
  rows: number;
  cells: Record<string, FlowCell>;
  arrows: FlowArrow[];
}

export interface FlowDoc {
  v: 1;
  sheets: FlowSheet[];
  activeSheet: string;
  /** The speech columns, when not policy's (a Public Forum or custom flow).
   *  Set when the flow starts; absent means `FLOW_COLUMNS`. */
  columns?: string[];
}

export interface CellPos {
  row: number;
  col: number;
}

export function cellKey(row: number, col: number): string {
  return `${row}:${col}`;
}

export function parseCellKey(key: string): CellPos | null {
  const m = /^(\d+):(\d+)$/.exec(key);
  if (!m) return null;
  return { row: Number(m[1]), col: Number(m[2]) };
}

let idCounter = 0;
export function newSheetId(): string {
  idCounter += 1;
  return `s${Date.now().toString(36)}${idCounter.toString(36)}${Math.random().toString(36).slice(2, 6)}`;
}

/** "Off 1", "Neg", "T" … → neg; "Adv 1", "Harms", "Case" … → aff. */
export function guessSide(name: string): FlowSide {
  const n = name.trim().toLowerCase();
  // Anywhere in the name: "Stocks DA", "Pharma CP", "Cap K", "T - Subsets".
  if (/(^|[\s\-_/(])(off|neg|da|cp|pic|k|t|theory|disad|disadvantage|counterplan|kritik|topicality)($|[\s\-_/):\d])/.test(n)) return 'neg';
  return 'aff';
}

export function makeSheet(name: string, side: FlowSide = guessSide(name)): FlowSheet {
  return { id: newSheetId(), name, side, rows: DEFAULT_ROWS, cells: {}, arrows: [] };
}

/** A new flow. With `columns` (another format's speeches) it carries them;
 *  a Public Forum flow starts with Pro and Con tabs instead of the layout's. */
export function newFlowDoc(
  layout: 'advantage' | 'stockIssues' = 'advantage',
  columns: readonly string[] | null = null,
): FlowDoc {
  const cols = columns ? cleanColumns([...columns]) : null;
  const pf = pfFirstSide(cols) !== null;
  const names = pf ? SHEETS_PF : layout === 'stockIssues' ? SHEETS_STOCK_ISSUES : SHEETS_ADVANTAGE;
  const sheets = names.map((n, i) => makeSheet(n, pf ? (i === 0 ? 'aff' : 'neg') : guessSide(n)));
  const doc: FlowDoc = { v: 1, sheets, activeSheet: sheets[0]!.id };
  if (cols && cols.join('|') !== FLOW_COLUMNS.join('|')) doc.columns = cols;
  return doc;
}

export function cloneDoc(doc: FlowDoc): FlowDoc {
  return JSON.parse(JSON.stringify(doc)) as FlowDoc;
}

export function getSheet(doc: FlowDoc, id: string): FlowSheet | null {
  return doc.sheets.find((s) => s.id === id) ?? null;
}

export function activeSheet(doc: FlowDoc): FlowSheet {
  return getSheet(doc, doc.activeSheet) ?? doc.sheets[0]!;
}

export function getCell(sheet: FlowSheet, row: number, col: number): FlowCell | null {
  return sheet.cells[cellKey(row, col)] ?? null;
}

/** A cell with no text and no formatting is not stored. */
function isBlank(c: FlowCell): boolean {
  return !c.text && !FLOW_MARKS.some((m) => c[m]) && !c.indent;
}

export function setCell(sheet: FlowSheet, row: number, col: number, cell: FlowCell | null): void {
  const k = cellKey(row, col);
  if (!cell || isBlank(cell)) {
    delete sheet.cells[k];
    return;
  }
  const clean: FlowCell = { text: cell.text };
  for (const m of FLOW_MARKS) if (cell[m]) clean[m] = true;
  if (cell.indent) clean.indent = Math.max(0, Math.min(3, Math.round(cell.indent)));
  if (cell.src) clean.src = cell.src;
  sheet.cells[k] = clean;
  if (row >= sheet.rows) sheet.rows = Math.min(MAX_ROWS, row + 1);
}

export function setCellText(sheet: FlowSheet, row: number, col: number, text: string): void {
  const prev = getCell(sheet, row, col);
  // Text edited by hand no longer quotes the card, but the jump still finds
  // it: the token resolves by the card's own anchor, not the cell's text.
  setCell(sheet, row, col, { ...(prev ?? { text: '' }), text });
}

export interface CellRange {
  r1: number;
  c1: number;
  r2: number;
  c2: number;
}

export function normRange(a: CellPos, b: CellPos): CellRange {
  return {
    r1: Math.min(a.row, b.row),
    c1: Math.min(a.col, b.col),
    r2: Math.max(a.row, b.row),
    c2: Math.max(a.col, b.col),
  };
}

export function forEachInRange(range: CellRange, fn: (row: number, col: number) => void): void {
  for (let r = range.r1; r <= range.r2; r++) {
    for (let c = range.c1; c <= range.c2; c++) fn(r, c);
  }
}

export function clearRange(sheet: FlowSheet, range: CellRange): void {
  forEachInRange(range, (r, c) => setCell(sheet, r, c, null));
}

/** Toggle a style on every written cell in the range: on for all unless
 *  every one already has it, then off. A single empty cell takes it too, so
 *  a style can be set before typing. */
export function toggleMark(sheet: FlowSheet, range: CellRange, mark: FlowMark): void {
  const cells: CellPos[] = [];
  forEachInRange(range, (row, col) => {
    if (getCell(sheet, row, col)) cells.push({ row, col });
  });
  if (cells.length === 0 && range.r1 === range.r2 && range.c1 === range.c2) {
    cells.push({ row: range.r1, col: range.c1 });
  }
  const allHave = cells.length > 0 && cells.every((p) => getCell(sheet, p.row, p.col)?.[mark]);
  for (const p of cells) {
    const prev = getCell(sheet, p.row, p.col) ?? { text: '' };
    const next: FlowCell = { ...prev, [mark]: !allHave };
    // Underline and double underline exclude each other.
    if (!allHave && mark === 'underline') next.dunder = false;
    if (!allHave && mark === 'dunder') next.underline = false;
    setCell(sheet, p.row, p.col, next);
  }
}

/** Turn every style off in the range (Clear). */
export function clearMarks(sheet: FlowSheet, range: CellRange): void {
  forEachInRange(range, (row, col) => {
    const prev = getCell(sheet, row, col);
    if (!prev) return;
    const next: FlowCell = { ...prev };
    for (const m of FLOW_MARKS) delete next[m];
    setCell(sheet, row, col, next);
  });
}

/** Insert one blank cell at `row` in each column of `c1..c2`, pushing only
 *  that column's cells down (Policy Flow's "+" between two cells): slot a
 *  missed argument into one speech without moving the others. */
export function insertCells(sheet: FlowSheet, row: number, c1: number, c2: number): void {
  const next: Record<string, FlowCell> = {};
  for (const [k, v] of Object.entries(sheet.cells)) {
    const p = parseCellKey(k);
    if (!p) continue;
    const shift = p.col >= c1 && p.col <= c2 && p.row >= row;
    next[cellKey(shift ? p.row + 1 : p.row, p.col)] = v;
  }
  sheet.cells = next;
  sheet.rows = Math.min(MAX_ROWS, sheet.rows + 1);
}

/** Delete the cells at rows r1..r2 in columns c1..c2, pulling only those
 *  columns up. */
export function deleteCells(sheet: FlowSheet, range: CellRange): void {
  const count = range.r2 - range.r1 + 1;
  const next: Record<string, FlowCell> = {};
  for (const [k, v] of Object.entries(sheet.cells)) {
    const p = parseCellKey(k);
    if (!p) continue;
    const inCols = p.col >= range.c1 && p.col <= range.c2;
    if (inCols && p.row >= range.r1 && p.row <= range.r2) continue;
    next[cellKey(inCols && p.row > range.r2 ? p.row - count : p.row, p.col)] = v;
  }
  sheet.cells = next;
}

/** Move the cells of rows r1..r2 (columns c1..c2) one row up or down. The
 *  cell they move onto slides to the other side of the run (Policy Flow's
 *  ⌘↑/⌘↓). False when the run is already at the top. */
export function moveCells(sheet: FlowSheet, range: CellRange, dir: -1 | 1): boolean {
  if (dir === -1 && range.r1 === 0) return false;
  if (dir === 1 && range.r2 + 1 >= MAX_ROWS) return false;
  for (let c = range.c1; c <= range.c2; c++) {
    const run: (FlowCell | null)[] = [];
    for (let r = range.r1; r <= range.r2; r++) run.push(getCell(sheet, r, c));
    const otherRow = dir === -1 ? range.r1 - 1 : range.r2 + 1;
    const other = getCell(sheet, otherRow, c);
    const start = range.r1 + dir;
    run.forEach((cell, i) => setCell(sheet, start + i, c, cell));
    setCell(sheet, dir === -1 ? range.r2 : range.r1, c, other);
  }
  return true;
}

export function shiftIndent(sheet: FlowSheet, range: CellRange, delta: 1 | -1): void {
  forEachInRange(range, (row, col) => {
    const prev = getCell(sheet, row, col);
    if (!prev?.text) return;
    setCell(sheet, row, col, { ...prev, indent: Math.max(0, Math.min(3, (prev.indent ?? 0) + delta)) });
  });
}

/** Insert `count` empty rows at `at`, pushing everything at or below down. */
export function insertRows(sheet: FlowSheet, at: number, count = 1): void {
  const next: Record<string, FlowCell> = {};
  for (const [k, v] of Object.entries(sheet.cells)) {
    const p = parseCellKey(k);
    if (!p) continue;
    next[cellKey(p.row >= at ? p.row + count : p.row, p.col)] = v;
  }
  sheet.cells = next;
  sheet.rows = Math.min(MAX_ROWS, sheet.rows + count);
}

/** Delete rows [from, to], pulling everything below up. */
export function deleteRows(sheet: FlowSheet, from: number, to: number): void {
  const count = to - from + 1;
  const next: Record<string, FlowCell> = {};
  for (const [k, v] of Object.entries(sheet.cells)) {
    const p = parseCellKey(k);
    if (!p) continue;
    if (p.row >= from && p.row <= to) continue;
    next[cellKey(p.row > to ? p.row - count : p.row, p.col)] = v;
  }
  sheet.cells = next;
  sheet.rows = Math.max(DEFAULT_ROWS, sheet.rows - count);
}

/** Last written row in a column, or -1. */
export function lastUsedRow(sheet: FlowSheet, col: number): number {
  let last = -1;
  for (const k of Object.keys(sheet.cells)) {
    const p = parseCellKey(k);
    if (p && p.col === col && p.row > last) last = p.row;
  }
  return last;
}

/** First row ≥ `from` where `count` consecutive cells in `col` are empty —
 *  so a run of sent rows never threads between rows already written. */
export function findFreeRun(sheet: FlowSheet, col: number, from: number, count: number): number {
  let start = Math.max(0, from);
  for (;;) {
    let clash = -1;
    for (let r = start; r < start + count; r++) {
      if (getCell(sheet, r, col)) clash = r;
    }
    if (clash < 0) return start;
    start = clash + 1;
  }
}

/** A unique tab name: "Off 5" → "Off 5 (2)" when taken. */
export function uniqueSheetName(doc: FlowDoc, base: string): string {
  const names = new Set(doc.sheets.map((s) => s.name.toLowerCase()));
  const clean = base.trim() || 'Sheet';
  if (!names.has(clean.toLowerCase())) return clean;
  for (let i = 2; ; i++) {
    const n = `${clean} (${i})`;
    if (!names.has(n.toLowerCase())) return n;
  }
}

/** Name for the next tab on a side: the next free "Off N" / "Adv N". */
export function nextSheetName(doc: FlowDoc, side: FlowSide): string {
  const prefix = side === 'neg' ? 'Off' : 'Adv';
  let max = 0;
  for (const s of doc.sheets) {
    const m = new RegExp(`^${prefix} (\\d+)$`, 'i').exec(s.name.trim());
    if (m) max = Math.max(max, Number(m[1]));
  }
  return uniqueSheetName(doc, `${prefix} ${max + 1}`);
}

/** Plain text of a range as tab-separated rows, for the clipboard. */
export function rangeToTsv(sheet: FlowSheet, range: CellRange): string {
  const lines: string[] = [];
  for (let r = range.r1; r <= range.r2; r++) {
    const cols: string[] = [];
    for (let c = range.c1; c <= range.c2; c++) {
      cols.push((getCell(sheet, r, c)?.text ?? '').replace(/[\t\n]+/g, ' '));
    }
    lines.push(cols.join('\t'));
  }
  return lines.join('\n');
}

/** Paste tab-separated text with its top-left at `at`. Columns past the last
 *  speech (`ncols`) are dropped. */
export function pasteTsv(
  sheet: FlowSheet,
  at: CellPos,
  tsv: string,
  ncols: number = FLOW_COLUMNS.length,
): CellRange | null {
  const lines = tsv.replace(/\r\n?/g, '\n').replace(/\n$/, '').split('\n');
  if (lines.length === 0) return null;
  let maxCol = at.col;
  lines.forEach((line, i) => {
    line.split('\t').forEach((text, j) => {
      const col = at.col + j;
      if (col >= ncols) return;
      maxCol = Math.max(maxCol, col);
      setCellText(sheet, at.row + i, col, text);
    });
  });
  return { r1: at.row, c1: at.col, r2: at.row + lines.length - 1, c2: maxCol };
}

/** Validate something parsed from storage or a file into a FlowDoc. */
export function coerceFlowDoc(raw: unknown): FlowDoc | null {
  if (!raw || typeof raw !== 'object') return null;
  const r = raw as { sheets?: unknown; activeSheet?: unknown; columns?: unknown };
  if (!Array.isArray(r.sheets) || r.sheets.length === 0) return null;
  const columns = cleanColumns(r.columns);
  const ncols = (columns ?? FLOW_COLUMNS).length;
  const sheets: FlowSheet[] = [];
  for (const s of r.sheets as unknown[]) {
    if (!s || typeof s !== 'object') continue;
    const o = s as Partial<FlowSheet>;
    const name = typeof o.name === 'string' && o.name.trim() ? o.name : 'Sheet';
    const sheet: FlowSheet = {
      id: typeof o.id === 'string' && o.id ? o.id : newSheetId(),
      name,
      side: o.side === 'neg' ? 'neg' : o.side === 'aff' ? 'aff' : guessSide(name),
      rows: DEFAULT_ROWS,
      cells: {},
      arrows: [],
    };
    if (o.cells && typeof o.cells === 'object') {
      for (const [k, v] of Object.entries(o.cells)) {
        const p = parseCellKey(k);
        if (!p || p.col >= ncols || p.row >= MAX_ROWS) continue;
        if (!v || typeof v !== 'object' || typeof (v as FlowCell).text !== 'string') continue;
        setCell(sheet, p.row, p.col, coerceCell(v as FlowCell & { style?: unknown }));
      }
    }
    if (typeof o.rows === 'number' && o.rows > sheet.rows) sheet.rows = Math.min(MAX_ROWS, Math.floor(o.rows));
    sheet.arrows = coerceArrows(o.arrows);
    sheets.push(sheet);
  }
  if (sheets.length === 0) return null;
  const active = typeof r.activeSheet === 'string' && sheets.some((s) => s.id === r.activeSheet)
    ? r.activeSheet
    : sheets[0]!.id;
  const out: FlowDoc = { v: 1, sheets, activeSheet: active };
  if (columns && columns.join('|') !== FLOW_COLUMNS.join('|')) out.columns = columns;
  return out;
}

/** A stored cell, including ones saved before the five styles replaced the
 *  Verbatim ones (a `style` field): a hat or pocket reads as double
 *  underlined (a pocket bold too), a block as underlined. */
export function coerceCell(c: FlowCell & { style?: unknown }): FlowCell {
  const out: FlowCell = { text: c.text };
  for (const m of FLOW_MARKS) if (c[m] === true) out[m] = true;
  if (c.style === 'hat' || c.style === 'pocket') out.dunder = true;
  if (c.style === 'pocket' || c.style === 'tag') out.bold = true;
  if (c.style === 'block' && !out.dunder) out.underline = true;
  if (c.style === 'analytic') out.italic = true;
  if (out.dunder) delete out.underline;
  if (typeof c.indent === 'number' && c.indent > 0) out.indent = c.indent;
  if (typeof c.src === 'string') out.src = c.src;
  return out;
}

export function coerceArrows(raw: unknown): FlowArrow[] {
  if (!Array.isArray(raw)) return [];
  const out: FlowArrow[] = [];
  const f = (n: unknown): number | null => (typeof n === 'number' && Number.isFinite(n) ? Math.min(1, Math.max(0, n)) : null);
  for (const a of raw as Record<string, unknown>[]) {
    if (!a || typeof a !== 'object') continue;
    const fx1 = f(a['fx1']), fy1 = f(a['fy1']), fx2 = f(a['fx2']), fy2 = f(a['fy2']);
    if (fx1 === null || fy1 === null || fx2 === null || fy2 === null) continue;
    out.push({ id: typeof a['id'] === 'string' && a['id'] ? a['id'] : newSheetId(), fx1, fy1, fx2, fy2 });
  }
  return out;
}

// ── Hats ──────────────────────────────────────────────────────────────────
// A double-underlined cell is a hat: what is written under it, in its
// column, is indented one step (until the next hat). The indent is set when
// it applies, not recomputed, so taking it off stays off.

/** Is there a hat above this cell in its column? */
export function underHat(sheet: FlowSheet, row: number, col: number): boolean {
  for (let r = row - 1; r >= 0; r--) if (getCell(sheet, r, col)?.dunder) return true;
  return false;
}

/** The cell became a hat (or stopped being one): move what's under it. */
export function reindentUnderHat(sheet: FlowSheet, row: number, col: number): void {
  const hat = getCell(sheet, row, col);
  const isHat = !!hat?.dunder;
  const stillUnder = underHat(sheet, row, col);
  if (hat && isHat) delete hat.indent;
  else if (hat && stillUnder && hat.text) hat.indent = 1;
  for (let r = row + 1; r < sheet.rows; r++) {
    const cell = getCell(sheet, r, col);
    if (!cell) continue;
    if (cell.dunder) break;
    if (isHat) cell.indent = Math.max(1, cell.indent ?? 0);
    else if (!stillUnder && cell.indent) {
      if (cell.indent > 1) cell.indent -= 1;
      else delete cell.indent;
    }
  }
}
